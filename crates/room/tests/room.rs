//! A real server and simulated phones connected over WebSocket.

use std::{
    net::Ipv4Addr,
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use svoyak_room::{
    ActionStyle, HostPanel, PanelAction, PlayerId, RoomConfig, RoomEvent, RoomHandle, RoomServer,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::broadcast,
    time::{sleep, timeout},
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

const ANSWER: &str = "секретный-ответ";

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

struct Game {
    server: RoomServer,
    room: RoomHandle,
    events: broadcast::Receiver<RoomEvent>,
}

impl Game {
    async fn new(config: RoomConfig) -> Self {
        let server = RoomServer::bind((Ipv4Addr::LOCALHOST, 0).into())
            .await
            .unwrap();
        let room = server.create_room(config);
        let events = room.subscribe();
        Self {
            server,
            room,
            events,
        }
    }

    async fn event(&mut self, wanted: impl Fn(&RoomEvent) -> bool) -> RoomEvent {
        timeout(ms(8000), async {
            loop {
                let event = self.events.recv().await.unwrap();
                if wanted(&event) {
                    return event;
                }
            }
        })
        .await
        .expect("no such event")
    }

    async fn answering(&mut self) -> (PlayerId, Vec<PlayerId>) {
        match self
            .event(|e| matches!(e, RoomEvent::Answering { .. } | RoomEvent::NobodyPressed))
            .await
        {
            RoomEvent::Answering { player, presses } => {
                (player, presses.iter().map(|p| p.player).collect())
            }
            _ => panic!("nobody pressed"),
        }
    }

    /// Read the question and wait until the buzzers light up.
    async fn light_buttons(&mut self) {
        self.room.start_reading();
        self.room.open(None);
        let RoomEvent::Opening { delay } =
            self.event(|e| matches!(e, RoomEvent::Opening { .. })).await
        else {
            unreachable!()
        };
        sleep(delay + ms(20)).await;
    }
}

struct Phone {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    started: Instant,
    offset: f64,
    /// Everything the server has sent to this phone.
    received: String,
}

impl Phone {
    async fn connect(game: &Game) -> Self {
        let url = game
            .server
            .join_url(&game.room, None)
            .replace("http://", "ws://")
            + "/ws";
        let (socket, _) = connect_async(url).await.unwrap();
        Self {
            socket,
            started: Instant::now(),
            offset: 0.0,
            received: String::new(),
        }
    }

    async fn join(game: &Game, name: &str) -> (Self, PlayerId, String) {
        let mut phone = Self::connect(game).await;
        phone
            .send(json!({"type": "join", "name": name, "token": null}))
            .await;
        let welcome = phone.receive("welcome").await;
        phone.synchronize().await;
        let id = PlayerId(welcome["player"].as_u64().unwrap() as u32);
        (phone, id, welcome["token"].as_str().unwrap().to_owned())
    }

    async fn send(&mut self, message: Value) {
        self.socket
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
    }

    async fn next(&mut self) -> Option<Value> {
        loop {
            match timeout(ms(8000), self.socket.next())
                .await
                .expect("the phone received nothing")?
            {
                Ok(Message::Text(text)) => {
                    self.received.push_str(&text);
                    return Some(serde_json::from_str(&text).unwrap());
                }
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    async fn receive(&mut self, kind: &str) -> Value {
        loop {
            let message = self.next().await.expect("connection closed");
            if message["type"] == kind {
                return message;
            }
        }
    }

    async fn state(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let state = self.receive("state").await;
            if wanted(&state) {
                return state;
            }
        }
    }

    fn local(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    async fn synchronize(&mut self) {
        let mut best = f64::INFINITY;
        for _ in 0..5 {
            let t0 = self.local();
            self.send(json!({"type": "sync", "t0": t0})).await;
            let reply = self.receive("sync").await;
            let t1 = self.local();
            if t1 - t0 < best {
                best = t1 - t0;
                self.offset = reply["server"].as_f64().unwrap() - (t0 + t1) / 2.0;
            }
        }
    }

    /// Press after `after`; the message is delayed on the way by `latency`.
    /// The moment is exact even when a busy machine wakes the test up late.
    async fn press(&mut self, after: Duration, latency: Duration) {
        let at = self.local() + self.offset + after.as_secs_f64() * 1000.0;
        sleep(after + latency).await;
        self.send(json!({"type": "press", "at": at})).await;
    }
}

#[tokio::test]
async fn first_to_press_wins_despite_slow_network() {
    let mut game = Game::new(RoomConfig::default()).await;
    let (mut anna, anna_id, _) = Phone::join(&game, "Анна").await;
    let (mut boris, boris_id, _) = Phone::join(&game, "Борис").await;
    let (mut vera, vera_id, _) = Phone::join(&game, "Вера").await;

    for _ in 0..3 {
        game.light_buttons().await;
        // Pressed by Anna, Boris, Vera; arrive from Vera, Boris, Anna.
        let (_, _, (winner, order)) = tokio::join!(
            async { tokio::join!(anna.press(ms(0), ms(190)), boris.press(ms(40), ms(100))) },
            vera.press(ms(80), ms(0)),
            game.answering(),
        );
        assert_eq!(winner, anna_id);
        assert_eq!(order, [anna_id, boris_id, vera_id]);
    }
}

#[tokio::test]
async fn many_players_press_in_reverse_order_of_arrival() {
    let mut game = Game::new(RoomConfig::default()).await;
    let mut phones = Vec::new();
    for i in 0..8 {
        phones.push(Phone::join(&game, &format!("Игрок {i}")).await);
    }
    let ids: Vec<_> = phones.iter().map(|p| p.1).collect();
    game.light_buttons().await;
    for (i, (mut phone, ..)) in phones.into_iter().enumerate() {
        let i = i as u64;
        tokio::spawn(async move {
            phone.press(ms(i * 20), ms(200 - i * 25)).await;
            phone.next().await;
            sleep(ms(500)).await;
        });
    }
    assert_eq!(game.answering().await, (ids[0], ids));
}

#[tokio::test]
async fn false_start_locks_the_button() {
    let mut game = Game::new(RoomConfig::default()).await;
    let (mut hasty, hasty_id, _) = Phone::join(&game, "Торопыга").await;
    let (mut calm, calm_id, _) = Phone::join(&game, "Спокойный").await;

    game.room.start_reading();
    hasty.state(|s| s["phase"]["name"] == "reading").await;
    hasty.press(ms(0), ms(0)).await;
    assert_eq!(
        game.event(|e| matches!(e, RoomEvent::FalseStart { .. }))
            .await,
        RoomEvent::FalseStart { player: hasty_id }
    );
    hasty.state(|s| s["you"]["locked_until"].is_number()).await;
    game.room.open(None);
    sleep(ms(250)).await;
    hasty.press(ms(0), ms(0)).await;
    calm.press(ms(50), ms(0)).await;
    assert_eq!(game.answering().await, (calm_id, vec![calm_id]));
}

#[tokio::test]
async fn wrong_answer_passes_the_turn() {
    let mut game = Game::new(RoomConfig::default()).await;
    let (mut anna, anna_id, _) = Phone::join(&game, "Анна").await;
    let (mut boris, boris_id, _) = Phone::join(&game, "Борис").await;
    game.light_buttons().await;
    anna.press(ms(0), ms(0)).await;
    assert_eq!(game.answering().await.0, anna_id);

    game.room.reject_answer(Some(ms(300)));
    anna.state(|s| s["you"]["excluded"] == true).await;
    sleep(ms(250)).await;
    anna.press(ms(0), ms(0)).await;
    boris.press(ms(20), ms(0)).await;
    assert_eq!(game.answering().await, (boris_id, vec![boris_id]));

    // Nobody is left to answer.
    game.room.reject_answer(None);
    game.event(|e| *e == RoomEvent::NobodyPressed).await;
}

#[tokio::test]
async fn player_returns_to_the_same_place_after_a_drop() {
    let mut game = Game::new(RoomConfig::default()).await;
    let (phone, id, token) = Phone::join(&game, "Анна").await;
    game.room.set_score(id, 300);
    game.room.start_reading();
    drop(phone); // dropped without a goodbye
    game.event(|e| *e == RoomEvent::PlayerDisconnected { player: id })
        .await;

    let mut phone = Phone::connect(&game).await;
    phone
        .send(json!({"type": "join", "name": "Анна", "token": token}))
        .await;
    assert_eq!(phone.receive("welcome").await["player"], id.0);
    let state = phone.state(|_| true).await;
    assert_eq!(state["phase"]["name"], "reading");
    assert_eq!(
        state["players"],
        json!([{"id": id.0, "name": "Анна", "connected": true, "score": 300}])
    );
    game.event(|e| *e == RoomEvent::PlayerReconnected { player: id })
        .await;

    phone.synchronize().await;
    game.light_buttons().await;
    phone.press(ms(0), ms(0)).await;
    assert_eq!(game.answering().await.0, id);
}

#[tokio::test]
async fn player_without_a_token_returns_by_name_once_offline() {
    let mut game = Game::new(RoomConfig::default()).await;
    let (phone, id, old_token) = Phone::join(&game, "Анна").await;
    game.room.set_score(id, 300);
    let mut other = Phone::connect(&game).await;
    let hello = json!({"type": "join", "name": " анна ", "token": null});
    other.send(hello.clone()).await;
    assert_eq!(other.receive("join_error").await["reason"], "name_taken");

    drop(phone);
    game.event(|e| matches!(e, RoomEvent::PlayerDisconnected { .. }))
        .await;
    other.send(hello).await;
    assert_eq!(other.receive("welcome").await["player"], id.0);
    game.event(|e| matches!(e, RoomEvent::PlayerReconnected { .. }))
        .await;
    other.state(|m| m["players"][0]["score"] == 300).await;

    // The old device does not push the new one out.
    let mut old = Phone::connect(&game).await;
    old.send(json!({"type": "join", "name": "Анна", "token": old_token}))
        .await;
    assert_eq!(old.receive("join_error").await["reason"], "name_taken");
}

#[tokio::test]
async fn silent_phone_is_reported_as_disconnected() {
    let mut game = Game::new(RoomConfig::default()).await;
    let (_phone, id, _) = Phone::join(&game, "Анна").await;
    game.event(|e| *e == RoomEvent::PlayerDisconnected { player: id })
        .await;
}

#[tokio::test]
async fn second_tab_replaces_the_first() {
    let mut game = Game::new(RoomConfig::default()).await;
    let (mut first, id, token) = Phone::join(&game, "Анна").await;
    let mut second = Phone::connect(&game).await;
    second
        .send(json!({"type": "join", "name": "Анна", "token": token}))
        .await;
    second.receive("welcome").await;
    assert_eq!(first.receive("bye").await["reason"], "replaced");
    assert!(first.next().await.is_none());
    drop(first);
    sleep(ms(100)).await;
    // Closing the old tab does not disconnect the new one.
    assert!(game.room.snapshot().await.unwrap().players[0].connected);
    game.room.remove_player(id);
    assert_eq!(second.receive("bye").await["reason"], "removed");
    game.event(|e| *e == RoomEvent::PlayerLeft { player: id })
        .await;
}

#[tokio::test]
async fn names_are_checked_and_can_be_corrected() {
    let game = Game::new(RoomConfig {
        max_players: 2,
        ..RoomConfig::default()
    })
    .await;
    let _anna = Phone::join(&game, "  Анна \n Мария ").await;
    assert_eq!(
        game.room.snapshot().await.unwrap().players[0].name,
        "Анна Мария"
    );

    let mut phone = Phone::connect(&game).await;
    for (name, reason) in [
        ("  ", "name_empty"),
        ("анна мария", "name_taken"),
        (&"я".repeat(21), "name_too_long"),
    ] {
        phone
            .send(json!({"type": "join", "name": name, "token": null}))
            .await;
        assert_eq!(phone.receive("join_error").await["reason"], reason);
    }
    phone
        .send(json!({"type": "join", "name": "Борис", "token": "чужой"}))
        .await;
    phone.receive("welcome").await;

    let mut late = Phone::connect(&game).await;
    late.send(json!({"type": "join", "name": "Вера", "token": null}))
        .await;
    assert_eq!(late.receive("join_error").await["reason"], "room_full");
}

fn panel(action: &str) -> HostPanel {
    HostPanel {
        question: "Вопрос".into(),
        answer: ANSWER.into(),
        actions: vec![PanelAction::new(action, "Верно", ActionStyle::Correct)],
        ..HostPanel::default()
    }
}

#[tokio::test]
async fn host_sees_the_answer_and_players_never_do() {
    let mut game = Game::new(RoomConfig::default()).await;
    let (mut player, id, _) = Phone::join(&game, "Анна").await;
    game.room.set_host_panel(panel("correct"));

    let mut host = Phone::connect(&game).await;
    host.send(json!({"type": "join_host", "key": game.room.host_key()}))
        .await;
    host.receive("welcome_host").await;
    let state = host.receive("host_state").await;
    assert_eq!(state["panel"]["answer"], ANSWER);

    // A player can neither join as the host nor send the host's commands.
    let mut cheat = Phone::connect(&game).await;
    cheat.send(json!({"type": "join_host", "key": "0"})).await;
    assert_eq!(cheat.receive("join_error").await["reason"], "wrong_key");
    let (mut cheat_player, ..) = Phone::join(&game, "Хитрец").await;
    cheat_player
        .send(json!({"type": "host_action", "id": "correct", "revision": state["revision"]}))
        .await;
    while cheat_player.next().await.is_some() {}

    game.light_buttons().await;
    player.press(ms(0), ms(0)).await;
    assert_eq!(game.answering().await.0, id);

    // A double tap counts once.
    let action = json!({"type": "host_action", "id": "correct", "revision": state["revision"]});
    host.send(action.clone()).await;
    host.send(action).await;
    game.event(|e| matches!(e, RoomEvent::HostAction { id, .. } if id == "correct"))
        .await;
    game.room.set_host_panel(panel("next"));
    game.room.close();
    player.state(|s| s["phase"]["name"] == "idle").await;
    while let Ok(event) = game.events.try_recv() {
        assert!(!matches!(event, RoomEvent::HostAction { .. }));
    }

    for phone in [&player, &cheat, &cheat_player] {
        assert!(
            !phone.received.is_empty() && !phone.received.contains(ANSWER),
            "{}",
            phone.received
        );
        assert!(!phone.received.contains(game.room.host_key()));
    }
}

async fn get(game: &Game, path: &str) -> String {
    let mut stream = TcpStream::connect(game.server.local_addr()).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    // Fonts are binary, only their headers matter.
    String::from_utf8_lossy(&response).into_owned()
}

/// Phones may have no internet, so everything the pages use must come from the room.
#[tokio::test]
async fn fonts_come_from_the_room() {
    let game = Game::new(RoomConfig::default()).await;
    let css = get(&game, "/style.css").await;
    let files: Vec<_> = css
        .split("url(")
        .skip(1)
        .map(|rest| rest.split(')').next().unwrap())
        .collect();
    assert_eq!(files.len(), 6);
    for file in files {
        let response = get(&game, file).await;
        assert!(response.starts_with("HTTP/1.1 200"), "{file}");
        assert!(response.contains("content-type: font/woff2"), "{file}");
    }
}

#[tokio::test]
async fn pages_open_by_link() {
    let game = Game::new(RoomConfig::default()).await;
    let code = game.room.code().to_owned();
    assert!(
        get(&game, &format!("/r/{code}"))
            .await
            .contains("Войти в игру")
    );
    assert!(
        get(&game, &format!("/r/{}", code.to_lowercase()))
            .await
            .starts_with("HTTP/1.1 200")
    );
    assert!(
        get(&game, &format!("/r/{code}/host"))
            .await
            .contains("Правильный ответ")
    );
    assert!(
        get(&game, "/")
            .await
            .contains(&format!("location: /r/{code}"))
    );
    assert!(get(&game, "/r/0000").await.starts_with("HTTP/1.1 404"));
    assert!(
        svoyak_room::qr_svg(&game.server.join_url(&game.room, None))
            .unwrap()
            .contains("<svg")
    );

    game.server.close_room(&code);
    assert!(
        get(&game, &format!("/r/{code}"))
            .await
            .starts_with("HTTP/1.1 404")
    );
    assert!(game.room.snapshot().await.is_none());
}
