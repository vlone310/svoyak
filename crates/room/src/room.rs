//! Одна комната: отдельная задача владеет состоянием и разбирает команды по очереди.

use std::{future::pending, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::{
    sync::{broadcast, mpsc, oneshot},
    time::Instant,
};

use crate::{
    buzzer::{Buzzer, BuzzerConfig, Decision, Phase, PlayerId, Press, PressOutcome},
    protocol::{ByeReason, JoinError, ServerMessage, You, as_millis, as_millis_opt},
};

#[derive(Debug, Clone)]
pub struct RoomConfig {
    pub max_players: usize,
    pub max_name_chars: usize,
    pub buzzer: BuzzerConfig,
}

impl Default for RoomConfig {
    fn default() -> Self {
        Self {
            max_players: 10,
            max_name_chars: 20,
            buzzer: BuzzerConfig::default(),
        }
    }
}

/// Экран ведущего. Игроки его не получают, поэтому здесь можно показывать ответ.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostPanel {
    pub title: String,
    pub question: String,
    pub answer: String,
    pub note: String,
    pub actions: Vec<HostAction>,
}

/// Кнопка ведущего. `id` придумывает приложение и получает его обратно
/// в [`RoomEvent::HostAction`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostAction {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub style: ActionStyle,
}

impl HostAction {
    pub fn new(id: impl Into<String>, label: impl Into<String>, style: ActionStyle) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            style,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionStyle {
    #[default]
    Plain,
    Primary,
    Correct,
    Wrong,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RoomEvent {
    HostConnected,
    HostDisconnected,
    /// Ведущий нажал кнопку, которая была на его текущей панели.
    HostAction {
        id: String,
    },
    PlayerJoined {
        player: PlayerId,
        name: String,
    },
    PlayerDisconnected {
        player: PlayerId,
    },
    PlayerReconnected {
        player: PlayerId,
    },
    /// Вышел сам или удалён; его место свободно.
    PlayerLeft {
        player: PlayerId,
    },
    /// Кнопки загорятся через `delay`: в этот же момент стоит дать сигнал на табло.
    Opening {
        #[serde(rename = "delay_ms", serialize_with = "as_millis")]
        delay: Duration,
    },
    FalseStart {
        player: PlayerId,
    },
    /// Первый нажавший определён. `presses` идут по порядку нажатия.
    Answering {
        player: PlayerId,
        presses: Vec<Press>,
    },
    /// Время вышло или отвечать больше некому.
    NobodyPressed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum PhaseView {
    Idle,
    Reading,
    Open {
        #[serde(serialize_with = "as_millis")]
        open_at: Duration,
        #[serde(serialize_with = "as_millis_opt")]
        closes_at: Option<Duration>,
    },
    Answering {
        player: PlayerId,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerView {
    pub id: PlayerId,
    pub name: String,
    pub connected: bool,
    pub score: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RoomSnapshot {
    pub phase: PhaseView,
    pub players: Vec<PlayerView>,
}

pub(crate) type Outbox = mpsc::Sender<ServerMessage>;

/// Чьё это соединение. Номер отличает его от прежних соединений того же человека.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Seat {
    Player(PlayerId, u64),
    Host(u64),
}

pub(crate) enum Command {
    Join {
        name: String,
        token: Option<String>,
        outbox: Outbox,
        reply: oneshot::Sender<Result<Seat, JoinError>>,
    },
    JoinHost {
        key: String,
        outbox: Outbox,
        reply: oneshot::Sender<Result<Seat, JoinError>>,
    },
    HostAction {
        id: String,
        revision: u64,
    },
    SetHostPanel(HostPanel),
    Press {
        player: PlayerId,
        claimed: Option<Duration>,
        arrived: Duration,
    },
    Disconnected(Seat),
    StartReading,
    Open(Option<Duration>),
    RejectAnswer(Option<Duration>),
    Close,
    SetScore(PlayerId, i64),
    Remove(PlayerId),
    Snapshot(oneshot::Sender<RoomSnapshot>),
    Shutdown,
}

/// Управление комнатой со стороны табло. Дёшево клонируется, команды не ждут
/// ответа; после закрытия комнаты они ничего не делают.
#[derive(Clone)]
pub struct RoomHandle {
    code: String,
    host_key: String,
    commands: mpsc::UnboundedSender<Command>,
    events: broadcast::Sender<RoomEvent>,
}

impl RoomHandle {
    pub(crate) fn spawn(code: String, config: RoomConfig, epoch: Instant) -> Self {
        let (commands, inbox) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(256);
        let host_key = random_secret();
        let room = Room {
            host_key: host_key.clone(),
            host: None,
            panel: HostPanel::default(),
            panel_revision: 0,
            buzzer: Buzzer::new(config.buzzer.clone()),
            config,
            epoch,
            players: Vec::new(),
            next_id: 1,
            next_connection: 0,
            events: events.clone(),
        };
        tokio::spawn(room.run(inbox));
        Self {
            code,
            host_key,
            commands,
            events,
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    /// Секрет ведущего; входит в ссылку [`crate::RoomServer::host_url`].
    pub fn host_key(&self) -> &str {
        &self.host_key
    }

    /// Заменить экран ведущего. Нажатия на кнопки прежнего экрана,
    /// которые ещё в пути, будут отброшены.
    pub fn set_host_panel(&self, panel: HostPanel) {
        self.send(Command::SetHostPanel(panel));
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RoomEvent> {
        self.events.subscribe()
    }

    /// Начали читать вопрос: снимает прошлые блокировки, нажатие теперь фальстарт.
    pub fn start_reading(&self) {
        self.send(Command::StartReading);
    }

    /// Зажечь кнопки. С `window` комната сама сообщит [`RoomEvent::NobodyPressed`],
    /// учтя нажатия, которые сделаны вовремя, но задержались в сети.
    pub fn open(&self, window: Option<Duration>) {
        self.send(Command::Open(window));
    }

    /// Ответ неверный: отвечавший выбывает до следующего вопроса, остальные жмут снова.
    pub fn reject_answer(&self, window: Option<Duration>) {
        self.send(Command::RejectAnswer(window));
    }

    /// Погасить кнопки: ответ верный или вопрос снят.
    pub fn close(&self) {
        self.send(Command::Close);
    }

    /// Счёт, который игрок видит на телефоне.
    pub fn set_score(&self, player: PlayerId, score: i64) {
        self.send(Command::SetScore(player, score));
    }

    pub fn remove_player(&self, player: PlayerId) {
        self.send(Command::Remove(player));
    }

    /// `None`, если комната закрыта.
    pub async fn snapshot(&self) -> Option<RoomSnapshot> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Snapshot(reply));
        answer.await.ok()
    }

    pub(crate) fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

struct Player {
    id: PlayerId,
    name: String,
    token: String,
    score: i64,
    connection: Connection,
}

type Connection = Option<(u64, Outbox)>;

struct Room {
    config: RoomConfig,
    epoch: Instant,
    buzzer: Buzzer,
    players: Vec<Player>,
    host_key: String,
    host: Connection,
    panel: HostPanel,
    panel_revision: u64,
    next_id: u32,
    next_connection: u64,
    events: broadcast::Sender<RoomEvent>,
}

impl Room {
    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Command>) {
        loop {
            let deadline = self.buzzer.deadline().map(|d| self.epoch + d);
            let timer = async {
                match deadline {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => pending().await,
                }
            };
            // Уже пришедшие нажатия разбираются раньше, чем принимается решение.
            tokio::select! {
                biased;
                command = inbox.recv() => match command {
                    None | Some(Command::Shutdown) => break,
                    Some(command) => self.handle(command),
                },
                () = timer => self.decide(),
            }
        }
        for player in &mut self.players {
            say_bye(&mut player.connection, ByeReason::RoomClosed);
        }
        say_bye(&mut self.host, ByeReason::RoomClosed);
    }

    fn now(&self) -> Duration {
        self.epoch.elapsed()
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Join {
                name,
                token,
                outbox,
                reply,
            } => {
                let _ = reply.send(self.join(&name, token.as_deref(), outbox));
            }
            Command::Press {
                player,
                claimed,
                arrived,
            } => match self.buzzer.press(player, claimed, arrived) {
                PressOutcome::Accepted => {}
                PressOutcome::FalseStart { .. } => self.emit(RoomEvent::FalseStart { player }),
                PressOutcome::Locked | PressOutcome::Ignored => return,
            },
            Command::JoinHost { key, outbox, reply } => {
                let _ = reply.send(self.join_host(&key, outbox));
            }
            Command::HostAction { id, revision } => {
                // Панель уже сменилась: кнопка нажата дважды или с опозданием.
                if revision == self.panel_revision && self.panel.actions.iter().any(|a| a.id == id)
                {
                    self.panel_revision += 1;
                    self.emit(RoomEvent::HostAction { id });
                    self.send_host_state();
                }
                return;
            }
            Command::SetHostPanel(panel) => {
                self.panel = panel;
                self.panel_revision += 1;
                self.send_host_state();
                return;
            }
            Command::Disconnected(Seat::Host(connection)) => {
                if self.host.as_ref().is_some_and(|(id, _)| *id == connection) {
                    self.host = None;
                    self.emit(RoomEvent::HostDisconnected);
                }
                return;
            }
            Command::Disconnected(Seat::Player(player, connection)) => {
                let Some(p) = self.players.iter_mut().find(|p| p.id == player) else {
                    return;
                };
                // Старое соединение могло закрыться уже после переподключения.
                if p.connection
                    .as_ref()
                    .is_none_or(|(id, _)| *id != connection)
                {
                    return;
                }
                p.connection = None;
                self.emit(RoomEvent::PlayerDisconnected { player });
            }
            Command::StartReading => self.buzzer.start_reading(self.now()),
            Command::Open(window) => {
                let now = self.now();
                let open_at = self.buzzer.open(now, window);
                self.emit(RoomEvent::Opening {
                    delay: open_at - now,
                });
            }
            Command::RejectAnswer(window) => {
                let now = self.now();
                let Some(open_at) = self.buzzer.reject_answer(now, window) else {
                    return;
                };
                self.emit(RoomEvent::Opening {
                    delay: open_at - now,
                });
            }
            Command::Close => self.buzzer.close(),
            Command::SetScore(player, score) => {
                let Some(p) = self.players.iter_mut().find(|p| p.id == player) else {
                    return;
                };
                p.score = score;
            }
            Command::Remove(player) => {
                let Some(index) = self.players.iter().position(|p| p.id == player) else {
                    return;
                };
                say_bye(
                    &mut self.players.remove(index).connection,
                    ByeReason::Removed,
                );
                self.buzzer.remove_player(player);
                self.emit(RoomEvent::PlayerLeft { player });
            }
            Command::Snapshot(reply) => {
                let _ = reply.send(RoomSnapshot {
                    phase: self.phase_view(),
                    players: self.player_views(),
                });
                return;
            }
            Command::Shutdown => return,
        }
        self.broadcast();
    }

    fn decide(&mut self) {
        let event = match self.buzzer.poll(self.now(), &mut rand::rng()) {
            None => return,
            Some(Decision::Winner { player, presses }) => RoomEvent::Answering { player, presses },
            Some(Decision::Nobody) => RoomEvent::NobodyPressed,
        };
        self.emit(event);
        self.broadcast();
    }

    fn join(&mut self, name: &str, token: Option<&str>, outbox: Outbox) -> Result<Seat, JoinError> {
        let known = token.and_then(|t| self.players.iter().position(|p| p.token == t));
        let index = match known {
            Some(index) => index,
            None => self.register(name)?,
        };
        let connection = self.new_connection();
        let player = &mut self.players[index];
        let id = player.id;
        let was_connected = player.connection.is_some();
        say_bye(&mut player.connection, ByeReason::Replaced);
        let _ = outbox.try_send(ServerMessage::Welcome {
            player: id,
            name: player.name.clone(),
            token: player.token.clone(),
        });
        player.connection = Some((connection, outbox));

        if known.is_none() {
            let name = self.players[index].name.clone();
            self.emit(RoomEvent::PlayerJoined { player: id, name });
        } else if !was_connected {
            self.emit(RoomEvent::PlayerReconnected { player: id });
        }
        Ok(Seat::Player(id, connection))
    }

    fn join_host(&mut self, key: &str, outbox: Outbox) -> Result<Seat, JoinError> {
        if key != self.host_key {
            return Err(JoinError::WrongKey);
        }
        let connection = self.new_connection();
        let _ = outbox.try_send(ServerMessage::WelcomeHost);
        let was_connected = self.host.is_some();
        say_bye(&mut self.host, ByeReason::Replaced);
        self.host = Some((connection, outbox));
        if !was_connected {
            self.emit(RoomEvent::HostConnected);
        }
        Ok(Seat::Host(connection))
    }

    fn new_connection(&mut self) -> u64 {
        self.next_connection += 1;
        self.next_connection
    }

    fn register(&mut self, name: &str) -> Result<usize, JoinError> {
        let printable: String = name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let name = printable.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(JoinError::NameEmpty);
        }
        if name.chars().count() > self.config.max_name_chars {
            return Err(JoinError::NameTooLong);
        }
        if self
            .players
            .iter()
            .any(|p| p.name.to_lowercase() == name.to_lowercase())
        {
            return Err(JoinError::NameTaken);
        }
        if self.players.len() >= self.config.max_players {
            return Err(JoinError::RoomFull);
        }
        let id = PlayerId(self.next_id);
        self.next_id += 1;
        self.buzzer.add_player(id);
        let token = random_secret();
        self.players.push(Player {
            id,
            name,
            token,
            score: 0,
            connection: None,
        });
        Ok(self.players.len() - 1)
    }

    fn emit(&self, event: RoomEvent) {
        let _ = self.events.send(event);
    }

    fn phase_view(&self) -> PhaseView {
        match *self.buzzer.phase() {
            Phase::Idle => PhaseView::Idle,
            Phase::Reading { .. } => PhaseView::Reading,
            Phase::Open {
                open_at, closes_at, ..
            } => PhaseView::Open { open_at, closes_at },
            Phase::Answering { player } => PhaseView::Answering { player },
        }
    }

    fn player_views(&self) -> Vec<PlayerView> {
        let view = |p: &Player| PlayerView {
            id: p.id,
            name: p.name.clone(),
            connected: p.connection.is_some(),
            score: p.score,
        };
        self.players.iter().map(view).collect()
    }

    fn send_host_state(&mut self) {
        let state = ServerMessage::HostState {
            phase: self.phase_view(),
            players: self.player_views(),
            panel: self.panel.clone(),
            revision: self.panel_revision,
        };
        if let Some((_, outbox)) = &self.host
            && outbox.try_send(state).is_err()
        {
            self.host = None;
            self.emit(RoomEvent::HostDisconnected);
        }
    }

    fn broadcast(&mut self) {
        self.send_host_state();
        let phase = self.phase_view();
        let players = self.player_views();
        for player in &mut self.players {
            let Some((_, outbox)) = &player.connection else {
                continue;
            };
            let button = self.buzzer.button(player.id).cloned().unwrap_or_default();
            let state = ServerMessage::State {
                phase: phase.clone(),
                you: You {
                    locked_until: button.locked_until,
                    excluded: button.excluded,
                    pressed: self.buzzer.has_pressed(player.id),
                },
                players: players.clone(),
            };
            // Очередь переполнена: телефон давно не читает. Соединение
            // закроется, и телефон переподключится сам.
            if outbox.try_send(state).is_err() {
                player.connection = None;
                let _ = self
                    .events
                    .send(RoomEvent::PlayerDisconnected { player: player.id });
            }
        }
    }
}

fn random_secret() -> String {
    format!("{:032x}", rand::random::<u128>())
}

fn say_bye(connection: &mut Connection, reason: ByeReason) {
    if let Some((_, outbox)) = connection.take() {
        let _ = outbox.try_send(ServerMessage::Bye { reason });
    }
}
