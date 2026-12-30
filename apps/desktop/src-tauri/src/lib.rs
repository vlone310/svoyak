mod editor;
mod library;

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use svoyak_room::{RoomConfig, RoomServer, qr_svg};
use svoyak_session::{Session, SessionState};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{broadcast::error::RecvError, oneshot};

use library::{ImportReport, Library, PackInfo};

/// Complete board state for the window.
const STATE_EVENT: &str = "state";
/// Core event, used for sounds.
const GAME_EVENT: &str = "game";
/// Preferred port; if it is taken, the system picks another one.
const PORT: u16 = 8080;

struct Board {
    /// Rooms close when the server is dropped, so it lives as long as the app.
    _server: RoomServer,
    session: Session,
    published: Mutex<Published>,
}

struct Published {
    seq: u64,
    pack_dir: Option<PathBuf>,
}

/// Board state with its number. Tauri delivers an event from the main thread ahead of events
/// queued earlier by other threads, so the window drops states older than the shown one.
#[derive(Clone, Serialize)]
struct Update {
    seq: u64,
    state: SessionState,
    /// Media paths in questions are relative to this folder; the bundled pack has none.
    pack_dir: Option<PathBuf>,
}

impl Board {
    async fn start(library: &Library) -> std::io::Result<Self> {
        let server = match RoomServer::bind((Ipv4Addr::UNSPECIFIED, PORT).into()).await {
            Ok(server) => server,
            Err(_) => RoomServer::bind((Ipv4Addr::UNSPECIFIED, 0).into()).await?,
        };
        let (pack, pack_dir) = library.last();
        let room = server.create_room(RoomConfig::default());
        let session = Session::start(&server, room, Some(pack), None);
        // For those who run the app from a terminal, including the end-to-end test.
        println!("Игроки: {}", session.state().borrow().join_url);
        println!("Ведущий: {}", session.host_url());
        Ok(Self {
            _server: server,
            session,
            published: Mutex::new(Published { seq: 0, pack_dir }),
        })
    }

    fn update(&self) -> Update {
        let mut published = self.published.lock().unwrap();
        published.seq += 1;
        Update {
            seq: published.seq,
            state: self.session.state().borrow().clone(),
            pack_dir: published.pack_dir.clone(),
        }
    }
}

#[derive(Serialize)]
struct HostEntry {
    url: String,
    qr_svg: String,
}

#[tauri::command]
fn snapshot(board: State<'_, Board>) -> Update {
    board.update()
}

/// Messages of the window go to the terminal: a release build has no console.
#[tauri::command]
fn log(message: String) {
    eprintln!("{message}");
}

#[tauri::command]
fn begin(board: State<'_, Board>) {
    board.session.begin();
}

#[tauri::command]
fn new_game(board: State<'_, Board>) {
    board.session.new_game();
}

/// The clip of the current question has ended or cannot be played.
#[tauri::command]
fn media_finished(board: State<'_, Board>) {
    board.session.media_finished();
}

/// The host's page shows answers, so the window asks for its link only on request.
#[tauri::command]
fn host_entry(board: State<'_, Board>) -> HostEntry {
    let url = board.session.host_url().to_owned();
    HostEntry {
        qr_svg: qr_svg(&url).unwrap_or_default(),
        url,
    }
}

#[tauri::command]
fn open_host_page(app: AppHandle, board: State<'_, Board>) -> Result<(), String> {
    app.opener()
        .open_url(board.session.host_url(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_fullscreen(window: WebviewWindow) -> Result<(), String> {
    let fullscreen = window.is_fullscreen().map_err(|e| e.to_string())?;
    window
        .set_fullscreen(!fullscreen)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn packs(library: State<'_, Library>) -> Result<Vec<PackInfo>, String> {
    library.list().map_err(|e| e.to_string())
}

#[tauri::command]
fn choose_pack(
    library: State<'_, Library>,
    board: State<'_, Board>,
    id: String,
) -> Result<(), String> {
    let (pack, dir) = library.open(&id).map_err(|e| e.to_string())?;
    if board.session.state().borrow().game.is_some() {
        return Err("Партия уже идёт".into());
    }
    board.published.lock().unwrap().pack_dir = dir;
    board.session.load_pack(pack);
    // The choice already works; failing to remember it is not worth an error.
    let _ = library.remember(&id);
    Ok(())
}

/// Asks for a `.siq` file and imports it. `None` when the user closes the file dialog.
#[tauri::command]
async fn import_siq(
    app: AppHandle,
    library: State<'_, Library>,
) -> Result<Option<ImportReport>, String> {
    let (sender, picked) = oneshot::channel();
    app.dialog()
        .file()
        .add_filter("Паки SIGame", &["siq"])
        .pick_file(|file| {
            // The receiver is gone only when the window is closing.
            let _ = sender.send(file);
        });
    let Ok(Some(file)) = picked.await else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || library.import_siq(&path))
        .await
        .map_err(|e| e.to_string())?
        .map(Some)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_packs_folder(app: AppHandle, library: State<'_, Library>) -> Result<(), String> {
    app.opener()
        .open_path(library.dir().to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Everyone plays from phones, so macOS sees an idle computer and would turn the
/// board off in the middle of a game. The system tool stops with the app.
#[cfg(target_os = "macos")]
#[allow(clippy::zombie_processes)] // it outlives this process, there is nothing to wait for
fn keep_display_on() {
    let app = std::process::id().to_string();
    let result = std::process::Command::new("/usr/bin/caffeinate")
        .args(["-d", "-i", "-w", &app])
        .spawn();
    if let Err(error) = result {
        eprintln!("the display may turn off: {error}");
    }
}

/// Forwards every change of the game to the window.
fn forward_updates(app: &AppHandle) {
    let board = app.state::<Board>();
    let mut state = board.session.state();
    let mut events = board.session.events();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        while state.changed().await.is_ok() {
            state.mark_unchanged();
            emit(&handle, STATE_EVENT, handle.state::<Board>().update());
        }
    });
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => emit(&handle, GAME_EVENT, event),
                // Late sounds are useless, so missed events are skipped.
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            }
        }
    });
}

fn emit(app: &AppHandle, name: &str, payload: impl Serialize + Clone) {
    if let Err(error) = app.emit(name, payload) {
        eprintln!("failed to send {name} to the window: {error}");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            snapshot,
            log,
            begin,
            new_game,
            media_finished,
            host_entry,
            open_host_page,
            toggle_fullscreen,
            packs,
            choose_pack,
            import_siq,
            open_packs_folder,
            editor::load_pack,
            editor::save_pack,
            editor::add_media,
        ])
        .setup(|app| {
            let library = Library::new(app.path().app_data_dir()?.join("packs"))?;
            // Pack media is served to the window straight from this folder.
            app.asset_protocol_scope()
                .allow_directory(library.dir(), true)?;
            app.manage(tauri::async_runtime::block_on(Board::start(&library))?);
            app.manage(library);
            forward_updates(app.handle());
            #[cfg(target_os = "macos")]
            keep_display_on();
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run the app");
}
