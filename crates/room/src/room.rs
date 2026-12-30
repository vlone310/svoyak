//! One room: a task owns the state and handles commands one by one.

use std::{future::pending, time::Duration};

use serde::Serialize;
use tokio::{
    sync::{broadcast, mpsc, oneshot},
    time::Instant,
};

use crate::{
    buzzer::{Buzzer, BuzzerConfig, Decision, Phase, PlayerId, Press, PressOutcome},
    panel::{HostPanel, PlayerPanel},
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

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RoomEvent {
    HostConnected,
    HostDisconnected,
    /// The host tapped a button that was on the current panel, or submitted
    /// a value from the input field.
    HostAction {
        id: String,
        value: Option<String>,
    },
    /// The same for a player.
    PlayerAction {
        player: PlayerId,
        id: String,
        value: Option<String>,
    },
    /// The player is typing in the field `id` but has not submitted yet.
    PlayerDraft {
        player: PlayerId,
        id: String,
        value: String,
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
    /// Left or was removed; the place is free.
    PlayerLeft {
        player: PlayerId,
    },
    /// The buzzers light up in `delay`: the big screen should signal at that moment.
    Opening {
        #[serde(rename = "delay_ms", serialize_with = "as_millis")]
        delay: Duration,
    },
    FalseStart {
        player: PlayerId,
    },
    /// The first press is determined. `presses` are in the order they were made.
    Answering {
        player: PlayerId,
        presses: Vec<Press>,
    },
    /// A press while someone else is answering. The room does not store these,
    /// but the app may put the player in a queue.
    LatePress {
        player: PlayerId,
    },
    /// Time is up or nobody is left to answer.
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

/// Whose connection it is. The number tells it from the same person's earlier ones.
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
        value: Option<String>,
        revision: u64,
    },
    SetHostPanel(HostPanel),
    PlayerAction {
        player: PlayerId,
        id: String,
        value: Option<String>,
        revision: u64,
    },
    PlayerDraft {
        player: PlayerId,
        id: String,
        value: String,
        revision: u64,
    },
    SetPlayerPanel(PlayerId, Option<PlayerPanel>),
    SetBuzzerConfig(BuzzerConfig),
    Exclude(PlayerId),
    GiveTurn(PlayerId),
    Press {
        player: PlayerId,
        claimed: Option<Duration>,
        arrived: Duration,
    },
    Disconnected(Seat),
    StartReading,
    NewQuestion,
    Limit(Duration),
    Open(Option<Duration>),
    RejectAnswer(Option<Duration>),
    Close,
    SetScore(PlayerId, i64),
    Remove(PlayerId),
    Snapshot(oneshot::Sender<RoomSnapshot>),
    Shutdown,
}

/// Controls the room from the app. Cheap to clone; commands do not wait for
/// a reply and do nothing once the room is closed.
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

    /// The host's secret, part of [`crate::RoomServer::host_url`].
    pub fn host_key(&self) -> &str {
        &self.host_key
    }

    /// Replaces the host's screen. Taps on the previous one that are still
    /// on their way will be dropped.
    pub fn set_host_panel(&self, panel: HostPanel) {
        self.send(Command::SetHostPanel(panel));
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RoomEvent> {
        self.events.subscribe()
    }

    /// Reading has started: lifts earlier locks; a press is now a false start.
    pub fn start_reading(&self) {
        self.send(Command::StartReading);
    }

    /// A new question that can be answered at once: lifts earlier locks and
    /// exclusions. [`Self::open`] comes next.
    pub fn new_question(&self) {
        self.send(Command::NewQuestion);
    }

    /// Gives the buzzers that are already lit this much time from now on.
    pub fn limit(&self, window: Duration) {
        self.send(Command::Limit(window));
    }

    /// Lights the buzzers. With `window` the room itself reports
    /// [`RoomEvent::NobodyPressed`], counting presses made in time but delayed on the way.
    pub fn open(&self, window: Option<Duration>) {
        self.send(Command::Open(window));
    }

    /// Wrong answer: whoever answered is out until the next question, the rest press again.
    pub fn reject_answer(&self, window: Option<Duration>) {
        self.send(Command::RejectAnswer(window));
    }

    /// Ignore the player's presses until the next question.
    pub fn exclude(&self, player: PlayerId) {
        self.send(Command::Exclude(player));
    }

    /// Lets a player answer without pressing, for example a question only for them.
    pub fn give_turn(&self, player: PlayerId) {
        self.send(Command::GiveTurn(player));
    }

    /// Shows the player a screen instead of the buzzer; `None` brings the buzzer back.
    /// The buzzer cannot be pressed while the screen is shown, so remove it
    /// before the question is read.
    pub fn set_player_panel(&self, player: PlayerId, panel: Option<PlayerPanel>) {
        self.send(Command::SetPlayerPanel(player, panel));
    }

    /// Changes the buzzer settings, for example to follow the rules of a pack.
    pub fn set_buzzer_config(&self, config: BuzzerConfig) {
        self.send(Command::SetBuzzerConfig(config));
    }

    /// Turns the buzzers off: the answer is correct or the question is dropped.
    pub fn close(&self) {
        self.send(Command::Close);
    }

    /// The score the player sees on the phone.
    pub fn set_score(&self, player: PlayerId, score: i64) {
        self.send(Command::SetScore(player, score));
    }

    pub fn remove_player(&self, player: PlayerId) {
        self.send(Command::Remove(player));
    }

    /// `None` if the room is closed.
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
    panel: Option<PlayerPanel>,
    panel_revision: u64,
}

/// A name without control characters and extra spaces.
fn clean(name: &str) -> String {
    let printable: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    printable.split_whitespace().collect::<Vec<_>>().join(" ")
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
            // Presses that have already arrived are handled before deciding.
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
                PressOutcome::Late => {
                    self.emit(RoomEvent::LatePress { player });
                    return;
                }
                PressOutcome::Locked | PressOutcome::Ignored => return,
            },
            Command::JoinHost { key, outbox, reply } => {
                let _ = reply.send(self.join_host(&key, outbox));
            }
            Command::HostAction {
                id,
                value,
                revision,
            } => {
                // The panel has changed since: a double or late tap.
                if revision == self.panel_revision && self.panel.offers(&id, value.as_deref()) {
                    self.panel_revision += 1;
                    self.emit(RoomEvent::HostAction { id, value });
                    self.send_host_state();
                }
                return;
            }
            Command::PlayerAction {
                player,
                id,
                value,
                revision,
            } => {
                let Some(p) = self.player_with_panel(player, revision) else {
                    return;
                };
                let panel = p.panel.as_ref();
                if !panel.is_some_and(|panel| panel.offers(&id, value.as_deref())) {
                    return;
                }
                p.panel_revision += 1;
                self.emit(RoomEvent::PlayerAction { player, id, value });
            }
            Command::PlayerDraft {
                player,
                id,
                value,
                revision,
            } => {
                let panel = self
                    .player_with_panel(player, revision)
                    .and_then(|p| p.panel.as_ref());
                if panel.is_some_and(|panel| panel.offers(&id, Some(&value))) {
                    self.emit(RoomEvent::PlayerDraft { player, id, value });
                }
                return;
            }
            Command::SetPlayerPanel(player, panel) => {
                let Some(p) = self.players.iter_mut().find(|p| p.id == player) else {
                    return;
                };
                if p.panel == panel {
                    return;
                }
                p.panel = panel;
                p.panel_revision += 1;
                self.send_player_state(player);
                return;
            }
            Command::SetBuzzerConfig(config) => {
                self.buzzer.set_config(config);
                return;
            }
            Command::Exclude(player) => self.buzzer.exclude(player),
            Command::GiveTurn(player) => self.buzzer.give_turn(player),
            Command::SetHostPanel(panel) if panel == self.panel => return,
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
                // The old connection may close after the player has already reconnected.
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
            Command::NewQuestion => {
                // Lighting the buzzers comes right after; phones need not see the gap.
                self.buzzer.reset();
                return;
            }
            Command::Limit(window) => self.buzzer.limit(self.now(), window),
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
        let (index, is_new) = match known.or_else(|| self.take_over(name)) {
            Some(index) => (index, false),
            None => (self.register(name)?, true),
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

        if is_new {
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

    /// Another browser on the phone or a closed private tab loses the token, so a player
    /// without connection can come back by name. The new token makes the old device ask
    /// for another name if two people share this one.
    fn take_over(&mut self, name: &str) -> Option<usize> {
        let name = clean(name).to_lowercase();
        let index = (self.players.iter())
            .position(|p| p.connection.is_none() && p.name.to_lowercase() == name)?;
        self.players[index].token = random_secret();
        Some(index)
    }

    fn register(&mut self, name: &str) -> Result<usize, JoinError> {
        let name = clean(name);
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
            panel: None,
            panel_revision: 0,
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

    fn player_with_panel(&mut self, player: PlayerId, revision: u64) -> Option<&mut Player> {
        let found = self.players.iter_mut().find(|p| p.id == player);
        found.filter(|p| p.panel_revision == revision)
    }

    fn broadcast(&mut self) {
        self.send_host_state();
        let ids: Vec<PlayerId> = self.players.iter().map(|p| p.id).collect();
        ids.into_iter().for_each(|id| self.send_player_state(id));
    }

    fn send_player_state(&mut self, id: PlayerId) {
        let phase = self.phase_view();
        let players = self.player_views();
        let button = self.buzzer.button(id).cloned().unwrap_or_default();
        let pressed = self.buzzer.has_pressed(id);
        let Some(player) = self.players.iter_mut().find(|p| p.id == id) else {
            return;
        };
        let Some((_, outbox)) = &player.connection else {
            return;
        };
        let state = ServerMessage::State {
            phase,
            you: You {
                locked_until: button.locked_until,
                excluded: button.excluded,
                pressed,
            },
            players,
            panel: player.panel.clone(),
            revision: player.panel_revision,
        };
        // The queue is full: the phone has not been reading for a long time.
        // The connection will close and the phone will reconnect.
        if outbox.try_send(state).is_err() {
            player.connection = None;
            self.emit(RoomEvent::PlayerDisconnected { player: id });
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
