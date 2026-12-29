use std::{
    collections::HashMap,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, RwLock},
    time::Duration,
};

use axum::{
    Router,
    body::Bytes,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{MethodRouter, get},
    serve::ListenerExt,
};
use futures_util::{SinkExt, StreamExt, stream::SplitStream};
use rand::seq::IndexedRandom;
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::{Instant, timeout},
};

use crate::{
    net::lan_addresses,
    protocol::{ClientMessage, ServerMessage},
    room::{Command, Outbox, RoomConfig, RoomHandle, Seat},
};

/// Phones sync their clocks every second, so silence means a lost connection.
const SILENCE_LIMIT: Duration = Duration::from_secs(5);
const MAX_MESSAGE_BYTES: usize = 4096;
const OUTBOX_SIZE: usize = 64;
/// No lookalike characters: people may type the code by hand.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

#[derive(Clone)]
struct Shared {
    rooms: Arc<RwLock<HashMap<String, RoomHandle>>>,
    epoch: Instant,
}

/// HTTP server with rooms. Runs while it is alive; dropping it closes the rooms.
pub struct RoomServer {
    shared: Shared,
    local_addr: SocketAddr,
    task: JoinHandle<()>,
}

impl RoomServer {
    /// Must be called inside a tokio runtime. Phones can only connect if the address
    /// is `0.0.0.0`; port 0 picks a free one.
    pub async fn bind(addr: SocketAddr) -> io::Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        let local_addr = listener.local_addr()?;
        let shared = Shared {
            rooms: Arc::default(),
            epoch: Instant::now(),
        };
        let app = router(shared.clone());
        // Otherwise the kernel may hold back small packets with presses.
        let listener = listener.tap_io(|stream| {
            let _ = stream.set_nodelay(true);
        });
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self {
            shared,
            local_addr,
            task,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn create_room(&self, config: RoomConfig) -> RoomHandle {
        let mut rooms = self.shared.rooms.write().unwrap();
        let code = loop {
            let code: String = (0..4)
                .map(|_| *CODE_ALPHABET.choose(&mut rand::rng()).unwrap() as char)
                .collect();
            if !rooms.contains_key(&code) {
                break code;
            }
        };
        let room = RoomHandle::spawn(code.clone(), config, self.shared.epoch);
        rooms.insert(code, room.clone());
        room
    }

    pub fn close_room(&self, code: &str) {
        if let Some(room) = self.shared.rooms.write().unwrap().remove(code) {
            room.send(Command::Shutdown);
        }
    }

    /// The link for phones. Without `ip` it uses the most likely address from
    /// [`lan_addresses`]; if that is the wrong one, pass another from the list.
    pub fn join_url(&self, room: &RoomHandle, ip: Option<IpAddr>) -> String {
        format!("{}/r/{}", self.origin(ip), room.code())
    }

    /// The host's private link. Whoever opens it sees the answers, so it must not be
    /// shown on the big screen. The key goes after `#`, which browsers do not send
    /// in the request.
    pub fn host_url(&self, room: &RoomHandle, ip: Option<IpAddr>) -> String {
        format!(
            "{}/r/{}/host#{}",
            self.origin(ip),
            room.code(),
            room.host_key()
        )
    }

    fn origin(&self, ip: Option<IpAddr>) -> String {
        let ip = ip.unwrap_or_else(|| {
            let bound = self.local_addr.ip();
            if bound.is_unspecified() {
                lan_addresses()
                    .first()
                    .copied()
                    .unwrap_or(Ipv4Addr::LOCALHOST)
                    .into()
            } else {
                bound
            }
        });
        format!("http://{}", SocketAddr::new(ip, self.local_addr.port()))
    }
}

impl Drop for RoomServer {
    fn drop(&mut self) {
        self.task.abort();
        for (_, room) in self.shared.rooms.write().unwrap().drain() {
            room.send(Command::Shutdown);
        }
    }
}

fn router(shared: Shared) -> Router {
    fn asset(mime: &'static str, body: impl Into<Bytes>) -> MethodRouter<Shared> {
        let body = body.into();
        get(move || async move {
            (
                [
                    (header::CONTENT_TYPE, mime),
                    (header::CACHE_CONTROL, "no-cache"),
                ],
                body,
            )
        })
    }
    // Phones may have no internet during the game, so the fonts come from here too.
    let fonts: [(&str, &'static [u8]); 6] = [
        (
            "golos-cyrillic",
            include_bytes!("../web/fonts/golos-cyrillic.woff2"),
        ),
        (
            "golos-latin",
            include_bytes!("../web/fonts/golos-latin.woff2"),
        ),
        (
            "sofia-cyrillic",
            include_bytes!("../web/fonts/sofia-cyrillic.woff2"),
        ),
        (
            "sofia-latin",
            include_bytes!("../web/fonts/sofia-latin.woff2"),
        ),
        (
            "unbounded-cyrillic",
            include_bytes!("../web/fonts/unbounded-cyrillic.woff2"),
        ),
        (
            "unbounded-latin",
            include_bytes!("../web/fonts/unbounded-latin.woff2"),
        ),
    ];
    let router = fonts
        .into_iter()
        .fold(Router::new(), |router, (name, font)| {
            router.route(&format!("/fonts/{name}.woff2"), asset("font/woff2", font))
        });
    router
        .route("/", get(index))
        .route("/r/{code}", get(player_page))
        .route("/r/{code}/host", get(host_page))
        .route("/r/{code}/ws", get(room_socket))
        .route(
            "/player.js",
            asset(
                "text/javascript; charset=utf-8",
                include_str!("../web/player.js"),
            ),
        )
        .route(
            "/host.js",
            asset(
                "text/javascript; charset=utf-8",
                include_str!("../web/host.js"),
            ),
        )
        .route(
            "/common.js",
            asset(
                "text/javascript; charset=utf-8",
                include_str!("../web/common.js"),
            ),
        )
        .route(
            "/style.css",
            asset("text/css; charset=utf-8", include_str!("../web/style.css")),
        )
        .with_state(shared)
}

fn find_room(shared: &Shared, code: &str) -> Option<RoomHandle> {
    shared
        .rooms
        .read()
        .unwrap()
        .get(&code.to_ascii_uppercase())
        .cloned()
}

fn no_room() -> Response {
    (
        StatusCode::NOT_FOUND,
        Html(include_str!("../web/no-room.html")),
    )
        .into_response()
}

/// With a single room it is enough to type the address without the code.
async fn index(State(shared): State<Shared>) -> Response {
    let rooms = shared.rooms.read().unwrap();
    let mut codes = rooms.keys();
    match (codes.next(), codes.next()) {
        (Some(code), None) => Redirect::temporary(&format!("/r/{code}")).into_response(),
        _ => no_room(),
    }
}

async fn player_page(State(shared): State<Shared>, Path(code): Path<String>) -> Response {
    room_page(&shared, &code, include_str!("../web/player.html"))
}

async fn host_page(State(shared): State<Shared>, Path(code): Path<String>) -> Response {
    room_page(&shared, &code, include_str!("../web/host.html"))
}

fn room_page(shared: &Shared, code: &str, page: &'static str) -> Response {
    match find_room(shared, code) {
        Some(_) => ([(header::CACHE_CONTROL, "no-cache")], Html(page)).into_response(),
        None => no_room(),
    }
}

async fn room_socket(
    State(shared): State<Shared>,
    Path(code): Path<String>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Some(room) = find_room(&shared, &code) else {
        return no_room();
    };
    upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| serve_socket(socket, room, shared.epoch))
}

async fn serve_socket(socket: WebSocket, room: RoomHandle, epoch: Instant) {
    let (mut sink, mut stream) = socket.split();
    let (outbox, mut outgoing) = mpsc::channel::<ServerMessage>(OUTBOX_SIZE);

    let read = async {
        // The room holds the last sender: once it lets go, the queue drains
        // and the connection closes.
        let (seat, sync) = join(&mut stream, &room, outbox, epoch).await?;
        read_messages(&mut stream, &room, seat, &sync, epoch).await;
        room.send(Command::Disconnected(seat));
        Some(())
    };
    let write = async {
        while let Some(message) = outgoing.recv().await {
            let Ok(json) = serde_json::to_string(&message) else {
                continue;
            };
            let bye = matches!(message, ServerMessage::Bye { .. });
            match timeout(SILENCE_LIMIT, sink.send(Message::text(json))).await {
                Ok(Ok(())) if !bye => {}
                _ => break,
            }
        }
        let _ = timeout(SILENCE_LIMIT, sink.close()).await;
    };
    tokio::pin!(read, write);
    tokio::select! {
        // Let the last message out, for example a refusal to join.
        _ = &mut read => write.await,
        () = &mut write => { let _ = timeout(SILENCE_LIMIT * 2, read).await; }
    }
}

async fn next_message(
    stream: &mut SplitStream<WebSocket>,
    epoch: Instant,
) -> Option<(ClientMessage, Duration)> {
    loop {
        let message = timeout(SILENCE_LIMIT, stream.next()).await.ok()??.ok()?;
        let arrived = epoch.elapsed();
        match message {
            Message::Text(text) => return Some((serde_json::from_str(&text).ok()?, arrived)),
            Message::Close(_) => return None,
            _ => {}
        }
    }
}

/// Waits for a successful join: after a refusal another name may be sent.
async fn join(
    stream: &mut SplitStream<WebSocket>,
    room: &RoomHandle,
    outbox: Outbox,
    epoch: Instant,
) -> Option<(Seat, mpsc::WeakSender<ServerMessage>)> {
    loop {
        let (reply, answer) = oneshot::channel();
        match next_message(stream, epoch).await? {
            (ClientMessage::Join { name, token }, _) => {
                room.send(Command::Join {
                    name,
                    token,
                    outbox: outbox.clone(),
                    reply,
                });
            }
            (ClientMessage::JoinHost { key }, _) => {
                room.send(Command::JoinHost {
                    key,
                    outbox: outbox.clone(),
                    reply,
                });
            }
            (ClientMessage::Sync { t0 }, server) => {
                outbox.try_send(ServerMessage::Sync { t0, server }).ok()?;
                continue;
            }
            _ => return None,
        }
        match answer.await.ok()? {
            Ok(seat) => return Some((seat, outbox.downgrade())),
            Err(reason) => outbox.try_send(ServerMessage::JoinError { reason }).ok()?,
        }
    }
}

async fn read_messages(
    stream: &mut SplitStream<WebSocket>,
    room: &RoomHandle,
    seat: Seat,
    outbox: &mpsc::WeakSender<ServerMessage>,
    epoch: Instant,
) {
    while let Some((message, arrived)) = next_message(stream, epoch).await {
        match (seat, message) {
            (_, ClientMessage::Sync { t0 }) => {
                let Some(outbox) = outbox.upgrade() else {
                    return;
                };
                if outbox
                    .try_send(ServerMessage::Sync {
                        t0,
                        server: arrived,
                    })
                    .is_err()
                {
                    return;
                }
            }
            (Seat::Player(player, _), ClientMessage::Press { at }) => {
                let claimed =
                    at.map(|ms| Duration::try_from_secs_f64(ms / 1000.0).unwrap_or_default());
                room.send(Command::Press {
                    player,
                    claimed,
                    arrived,
                });
            }
            (Seat::Player(player, _), ClientMessage::Leave) => {
                room.send(Command::Remove(player));
                return;
            }
            (
                Seat::Host(_),
                ClientMessage::HostAction {
                    id,
                    value,
                    revision,
                },
            ) => {
                room.send(Command::HostAction {
                    id,
                    value,
                    revision,
                });
            }
            (
                Seat::Player(player, _),
                ClientMessage::PlayerAction {
                    id,
                    value,
                    revision,
                },
            ) => {
                room.send(Command::PlayerAction {
                    player,
                    id,
                    value,
                    revision,
                });
            }
            (
                Seat::Player(player, _),
                ClientMessage::PlayerDraft {
                    id,
                    value,
                    revision,
                },
            ) => {
                room.send(Command::PlayerDraft {
                    player,
                    id,
                    value,
                    revision,
                });
            }
            _ => return,
        }
    }
}
