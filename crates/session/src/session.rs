use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};

use serde::Serialize;
use svoyak_core::{Bid, Event, Game, GameState, HostCommand, Pack, Phase, PlayerCommand, PlayerId};
use svoyak_room::{BuzzerConfig, PlayerId as PhoneId, RoomEvent, RoomHandle, RoomServer, qr_svg};
use tokio::{
    sync::{broadcast, mpsc, watch},
    time::{MissedTickBehavior, interval},
};

use crate::panels::{self, Field, HostMenu, HostTap};

const TICK: Duration = Duration::from_millis(100);
/// The room times penalties by the moment of the press, the core by the moment it
/// hears about it. The core's penalty is this much shorter, so that it never
/// rejects a press the room has already accepted.
const PENALTY_SLACK: f64 = 0.35;

/// Everything the big screen may show. The correct answer appears only inside
/// [`Phase::Reveal`]; the host's link is available from [`Session::host_url`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionState {
    /// `None` until a pack is loaded.
    pub pack_title: Option<String>,
    /// Including the final.
    pub round_count: usize,
    pub join_url: String,
    pub join_qr_svg: String,
    pub host_connected: bool,
    /// In the lobby these are the people in the room, during a game its players.
    /// Ids are the same as in `game`.
    pub players: Vec<SessionPlayer>,
    /// `None` in the lobby.
    pub game: Option<GameState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionPlayer {
    pub id: PlayerId,
    pub name: String,
    pub connected: bool,
}

enum Request {
    Begin,
    NewGame,
    LoadPack(Box<Pack>),
    MediaFinished,
    Host(HostCommand),
}

/// A game in a room. Dropping it stops the game; the room stays open.
pub struct Session {
    requests: mpsc::UnboundedSender<Request>,
    state: watch::Receiver<SessionState>,
    events: broadcast::Sender<Event>,
    host_url: String,
}

impl Session {
    /// Must be called inside a tokio runtime. Without a `pack` people can already
    /// join, and the game begins after [`Self::load_pack`]. `join_ip` overrides the address
    /// that goes into the links, see [`RoomServer::join_url`].
    pub fn start(
        server: &RoomServer,
        room: RoomHandle,
        pack: Option<Pack>,
        join_ip: Option<std::net::IpAddr>,
    ) -> Self {
        let join_url = server.join_url(&room, join_ip);
        let host_url = server.host_url(&room, join_ip);
        let state = SessionState {
            pack_title: None,
            round_count: 0,
            join_qr_svg: qr_svg(&join_url).unwrap_or_default(),
            join_url,
            host_connected: false,
            players: Vec::new(),
            game: None,
        };
        let (requests, inbox) = mpsc::unbounded_channel();
        let (publish, state_rx) = watch::channel(state.clone());
        let (events, _) = broadcast::channel(256);
        let phone_events = room.subscribe();
        let runner = Runner {
            room,
            pack,
            game: None,
            seats: Vec::new(),
            people: Vec::new(),
            menu: HostMenu::None,
            error: String::new(),
            drafts: BTreeMap::new(),
            buttons: Buttons::Off,
            sent_scores: HashMap::new(),
            state,
            publish,
            events: events.clone(),
            last_tick: Instant::now(),
        };
        tokio::spawn(runner.run(inbox, phone_events));
        Self {
            requests,
            state: state_rx,
            events,
            host_url,
        }
    }

    pub fn state(&self) -> watch::Receiver<SessionState> {
        self.state.clone()
    }

    /// What happens in the game, for sounds and animations.
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Whoever opens this link sees the answers. Never put it on the big screen
    /// without the host asking for it.
    pub fn host_url(&self) -> &str {
        &self.host_url
    }

    /// Starts the game with everyone in the room. The host has the same button.
    pub fn begin(&self) {
        self.request(Request::Begin);
    }

    /// Ends the current game and returns to the lobby with the same people.
    pub fn new_game(&self) {
        self.request(Request::NewGame);
    }

    /// Replaces the pack. Works only in the lobby.
    pub fn load_pack(&self, pack: Pack) {
        self.request(Request::LoadPack(Box::new(pack)));
    }

    /// The big screen has played the clip that [`GameState::media_playing`] is about,
    /// or cannot play it. The question's timer starts now.
    pub fn media_finished(&self) {
        self.request(Request::MediaFinished);
    }

    /// The host's command given on the computer. Ignored if it makes no sense now.
    pub fn host(&self, command: HostCommand) {
        self.request(Request::Host(command));
    }

    fn request(&self, request: Request) {
        let _ = self.requests.send(request);
    }
}

fn round_count(pack: &Pack) -> usize {
    pack.rounds.len() + usize::from(pack.final_round.is_some())
}

/// A player's place in the game. The phone changes if the person leaves the room
/// and comes back under the same name.
struct Seat {
    player: PlayerId,
    name: String,
    phone: Option<PhoneId>,
}

struct Person {
    phone: PhoneId,
    name: String,
    connected: bool,
}

/// What the room's buttons were last told to do.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Buttons {
    Off,
    Reading,
    Open {
        attempted: Vec<PlayerId>,
        /// The time to press is running: it does not while a clip plays.
        timed: bool,
    },
    Turn(PlayerId),
}

struct Runner {
    room: RoomHandle,
    pack: Option<Pack>,
    game: Option<Game>,
    seats: Vec<Seat>,
    people: Vec<Person>,
    menu: HostMenu,
    /// Why the last attempt to begin failed.
    error: String,
    /// Final answers typed but not sent; used when time runs out.
    drafts: BTreeMap<PlayerId, String>,
    buttons: Buttons,
    sent_scores: HashMap<PhoneId, i64>,
    state: SessionState,
    publish: watch::Sender<SessionState>,
    events: broadcast::Sender<Event>,
    last_tick: Instant,
}

impl Runner {
    async fn run(
        mut self,
        mut inbox: mpsc::UnboundedReceiver<Request>,
        mut phone_events: broadcast::Receiver<RoomEvent>,
    ) {
        let mut ticks = interval(TICK);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        self.refresh_people().await;
        loop {
            tokio::select! {
                request = inbox.recv() => {
                    let Some(request) = request else { return };
                    self.advance();
                    self.handle_request(request);
                }
                event = phone_events.recv() => {
                    self.advance();
                    match event {
                        Ok(event) => self.handle_phone(event).await,
                        Err(broadcast::error::RecvError::Lagged(_)) => self.refresh_people().await,
                        Err(broadcast::error::RecvError::Closed) => return,
                    }
                }
                _ = ticks.tick() => self.advance(),
            }
            self.sync();
        }
    }

    // ---- Input ----

    fn handle_request(&mut self, request: Request) {
        match request {
            Request::Begin => self.begin(),
            Request::NewGame => self.game = None,
            Request::LoadPack(pack) if self.game.is_none() => {
                self.error.clear();
                self.pack = Some(*pack);
            }
            Request::LoadPack(_) => {}
            Request::MediaFinished => {
                let events = self.game.as_mut().map(Game::media_finished);
                self.report(events);
            }
            Request::Host(command) => self.host(command),
        }
    }

    async fn handle_phone(&mut self, event: RoomEvent) {
        match event {
            RoomEvent::HostConnected => self.state.host_connected = true,
            RoomEvent::HostDisconnected => self.state.host_connected = false,
            RoomEvent::PlayerJoined { .. }
            | RoomEvent::PlayerDisconnected { .. }
            | RoomEvent::PlayerReconnected { .. }
            | RoomEvent::PlayerLeft { .. } => self.refresh_people().await,
            RoomEvent::Opening { .. } => {}
            RoomEvent::FalseStart { player } => {
                // Outside of Reading the core would take this for a real press.
                let reading = matches!(self.phase(), Some(Phase::Reading { .. }));
                if let Some(player) = self.seat_of(player).filter(|_| reading) {
                    self.play(player, PlayerCommand::Buzz);
                }
            }
            RoomEvent::Answering { player, presses } => {
                if !matches!(self.phase(), Some(Phase::Buzzing { .. })) {
                    return;
                }
                let accepted = self
                    .seat_of(player)
                    .is_some_and(|p| self.play(p, PlayerCommand::Buzz));
                if !accepted {
                    // Forget what the room was told, so that the buttons are lit again.
                    self.buttons = Buttons::Off;
                } else if self.queue_presses() {
                    presses
                        .iter()
                        .skip(1)
                        .for_each(|press| self.queue(press.player));
                }
            }
            RoomEvent::LatePress { player } if self.queue_presses() => self.queue(player),
            RoomEvent::LatePress { .. } => {}
            RoomEvent::NobodyPressed => {
                if matches!(self.phase(), Some(Phase::Buzzing { .. })) {
                    // Nobody is left to wait for, so a clip still playing is cut off first.
                    if self.game.as_ref().is_some_and(|g| g.state().media_playing) {
                        self.host(HostCommand::Continue);
                    }
                    self.host(HostCommand::Continue);
                }
            }
            RoomEvent::PlayerDraft { player, value, .. } => {
                if let Some(player) = self.seat_of(player) {
                    self.drafts.insert(player, value);
                }
            }
            RoomEvent::PlayerAction { player, id, value } => {
                let Some(player) = self.seat_of(player) else {
                    return;
                };
                let command = match value {
                    None => panels::decode(&id),
                    Some(value) => {
                        panels::decode(&id).and_then(|field| field_command(field, value))
                    }
                };
                if let Some(command) = command {
                    self.play(player, command);
                }
            }
            RoomEvent::HostAction { id, value: None } => {
                if let Some(tap) = panels::decode(&id) {
                    self.host_tap(tap);
                }
            }
            RoomEvent::HostAction {
                id,
                value: Some(value),
            } => match panels::decode(&id) {
                Some(Field::Score(player)) => {
                    if let Ok(score) = value.parse() {
                        self.host(HostCommand::SetScore { player, score });
                    }
                    self.menu = HostMenu::None;
                }
                Some(Field::BidFor(player)) => {
                    if let Some(command) = field_command(Field::Bid, value) {
                        self.play(player, command);
                    }
                }
                _ => {}
            },
        }
    }

    fn host_tap(&mut self, tap: HostTap) {
        self.menu = HostMenu::None;
        match tap {
            HostTap::Begin => self.begin(),
            HostTap::NewGame => self.game = None,
            HostTap::Game(command) => self.host(command),
            HostTap::PlayFor(player, command) => {
                self.play(player, command);
            }
            HostTap::StopWaiting => self.stop_waiting(),
            HostTap::Menu(menu) => self.menu = menu,
            HostTap::Remove(player) if self.game.is_none() => {
                self.room.remove_player(PhoneId(player.0));
            }
            HostTap::Remove(_) => {}
        }
    }

    // ---- The game ----

    fn phase(&self) -> Option<&Phase> {
        self.game.as_ref().map(|g| &g.state().phase)
    }

    fn queue_presses(&self) -> bool {
        self.game.as_ref().is_some_and(|g| g.rules().queue_presses)
    }

    fn queue(&mut self, phone: PhoneId) {
        if let Some(player) = self
            .seat_of(phone)
            .filter(|_| matches!(self.phase(), Some(Phase::Answering { .. })))
        {
            self.play(player, PlayerCommand::Buzz);
        }
    }

    fn seat_of(&self, phone: PhoneId) -> Option<PlayerId> {
        self.seats
            .iter()
            .find(|s| s.phone == Some(phone))
            .map(|s| s.player)
    }

    fn begin(&mut self) {
        if self.game.is_some() {
            return;
        }
        let Some(mut pack) = self.pack.clone() else {
            return;
        };
        let penalty = pack.rules.timers.false_start;
        pack.rules.timers.false_start = penalty.map(|s| (s - PENALTY_SLACK).max(s.min(0.05)));
        let players = self
            .people
            .iter()
            .map(|p| (PlayerId(p.phone.0), p.name.clone()))
            .collect();
        match Game::new(pack, players) {
            Ok(game) => {
                self.room.set_buzzer_config(BuzzerConfig {
                    false_start_lock: Duration::try_from_secs_f64(penalty.unwrap_or(0.0))
                        .unwrap_or_default(),
                    ..BuzzerConfig::default()
                });
                self.seats = (self.people.iter())
                    .map(|p| Seat {
                        player: PlayerId(p.phone.0),
                        name: p.name.clone(),
                        phone: Some(p.phone),
                    })
                    .collect();
                self.game = Some(game);
                self.error.clear();
                self.menu = HostMenu::None;
                self.drafts.clear();
                self.last_tick = Instant::now();
            }
            Err(error) => self.error = error.to_string(),
        }
    }

    /// Returns whether the core accepted the command.
    fn play(&mut self, player: PlayerId, command: PlayerCommand) -> bool {
        let result = self.game.as_mut().map(|game| game.player(player, command));
        self.report(result.and_then(Result::ok))
    }

    fn host(&mut self, command: HostCommand) {
        let result = self.game.as_mut().map(|game| game.host(command));
        self.report(result.and_then(Result::ok));
    }

    fn report(&self, events: Option<Vec<Event>>) -> bool {
        let accepted = events.is_some();
        for event in events.into_iter().flatten() {
            let _ = self.events.send(event);
        }
        accepted
    }

    fn advance(&mut self) {
        // Whole milliseconds; the rest carries over to the next call.
        let mut elapsed = Duration::from_millis(self.last_tick.elapsed().as_millis() as u64);
        self.last_tick += elapsed;
        let Some(state) = self.game.as_ref().map(Game::state).filter(|s| !s.paused) else {
            return;
        };
        if let Some(left) = state.timer.map(|t| Duration::from_millis(t.remaining_ms)) {
            match state.phase {
                // The room decides when it is too late to press: it knows about
                // presses that were made in time but are still on their way.
                Phase::Buzzing { .. } => {
                    elapsed = elapsed.min(left.saturating_sub(Duration::from_millis(1)))
                }
                Phase::FinalAnswers { .. } if elapsed >= left && !left.is_zero() => {
                    self.submit_drafts()
                }
                _ => {}
            }
        }
        let events = self.game.as_mut().map(|game| game.advance(elapsed));
        self.report(events);
    }

    fn submit_drafts(&mut self) {
        for (player, text) in std::mem::take(&mut self.drafts) {
            if !text.trim().is_empty() {
                self.play(player, PlayerCommand::Answer { text });
            }
        }
    }

    /// Those who have not moved get what the timer would have given them.
    fn stop_waiting(&mut self) {
        let (waiting, command) = match self.phase() {
            Some(Phase::FinalBets { waiting, .. }) => {
                (waiting.clone(), PlayerCommand::FinalBet { amount: 1 })
            }
            Some(Phase::FinalAnswers { waiting, .. }) => (
                waiting.clone(),
                PlayerCommand::Answer {
                    text: String::new(),
                },
            ),
            _ => return,
        };
        if matches!(command, PlayerCommand::Answer { .. }) {
            self.submit_drafts();
        }
        for player in waiting {
            // Whoever had a draft has already answered; the core rejects the repeat.
            self.play(player, command.clone());
        }
    }

    async fn refresh_people(&mut self) {
        let Some(snapshot) = self.room.snapshot().await else {
            return;
        };
        let known: Vec<PhoneId> = self.people.iter().map(|p| p.phone).collect();
        self.people = (snapshot.players.into_iter())
            .map(|p| Person {
                phone: p.id,
                name: p.name,
                connected: p.connected,
            })
            .collect();
        let people = &self.people;
        for seat in &mut self.seats {
            if !people.iter().any(|p| Some(p.phone) == seat.phone) {
                let same_name = |p: &&Person| p.name.to_lowercase() == seat.name.to_lowercase();
                seat.phone = people.iter().find(same_name).map(|p| p.phone);
            }
        }
        // Too late for the current question: a spectator must never press, and
        // a player who left and came back might have already answered.
        if matches!(self.buttons, Buttons::Reading | Buttons::Open { .. }) {
            let new = people.iter().filter(|p| !known.contains(&p.phone));
            new.for_each(|p| self.room.exclude(p.phone));
        }
    }

    // ---- Output ----

    fn sync(&mut self) {
        if !matches!(self.phase(), Some(Phase::FinalAnswers { .. })) {
            self.drafts.clear();
        }
        self.sync_phones();
        self.sync_buttons();
        let host = match &self.game {
            Some(game) => panels::host_panel(&game.host_state(), self.menu),
            None => {
                let people: Vec<_> = (self.people.iter())
                    .map(|p| (PlayerId(p.phone.0), p.name.as_str()))
                    .collect();
                let pack = self.pack.as_ref().map(|p| p.title.as_str());
                panels::lobby_host_panel(pack, &people, &self.error, self.menu)
            }
        };
        self.room.set_host_panel(host);
        self.publish();
    }

    fn sync_phones(&mut self) {
        let state = self.game.as_ref().map(Game::state);
        for person in &self.people {
            let player = self.seat_of(person.phone);
            let panel = match (state, player) {
                (Some(state), Some(player)) => panels::player_panel(state, player),
                (Some(_), None) => Some(panels::spectator_panel()),
                (None, _) => None,
            };
            self.room.set_player_panel(person.phone, panel);
        }
        let mut scores = HashMap::new();
        for person in &self.people {
            let player = self.seat_of(person.phone);
            let found = state.and_then(|s| s.players.iter().find(|p| Some(p.id) == player));
            let score = found.map_or(0, |p| p.score);
            if self.sent_scores.get(&person.phone).copied().unwrap_or(0) != score {
                self.room.set_score(person.phone, score);
            }
            scores.insert(person.phone, score);
        }
        self.sent_scores = scores;
    }

    fn sync_buttons(&mut self) {
        let state = self.game.as_ref().map(Game::state);
        let wanted = match state.map(|s| (&s.phase, s.paused)) {
            Some((Phase::Reading { .. }, false)) => Buttons::Reading,
            Some((Phase::Buzzing { attempted, .. }, false)) => Buttons::Open {
                attempted: attempted.clone(),
                timed: state.is_some_and(|s| s.timer.is_some()),
            },
            Some((Phase::Answering { player, .. }, _)) => Buttons::Turn(*player),
            _ => Buttons::Off,
        };
        if wanted == self.buttons {
            return;
        }
        match &wanted {
            Buttons::Off => self.room.close(),
            Buttons::Reading => {
                self.room.start_reading();
                self.exclude_except_active(&[]);
            }
            Buttons::Open { attempted, .. } => {
                let timer = state.and_then(|s| s.timer);
                let window = timer.map(|t| Duration::from_millis(t.remaining_ms));
                match (&self.buttons, window) {
                    // The clip has ended. Lighting the buttons again would drop a press
                    // that has just been made.
                    (
                        Buttons::Open {
                            attempted: lit_for, ..
                        },
                        Some(window),
                    ) if lit_for == attempted => self.room.limit(window),
                    (before, _) => {
                        if *before == Buttons::Off {
                            self.room.new_question();
                        }
                        self.exclude_except_active(attempted);
                        self.room.open(window);
                    }
                }
            }
            Buttons::Turn(player) => {
                let seat = self.seats.iter().find(|s| s.player == *player);
                match seat.and_then(|s| s.phone) {
                    Some(phone) => self.room.give_turn(phone),
                    None => self.room.close(),
                }
            }
        }
        self.buttons = wanted;
    }

    /// Spectators, players out of this round and those who already answered.
    fn exclude_except_active(&self, attempted: &[PlayerId]) {
        let Some(state) = self.game.as_ref().map(Game::state) else {
            return;
        };
        for person in &self.people {
            let player = self.seat_of(person.phone);
            let active = state
                .players
                .iter()
                .any(|p| Some(p.id) == player && p.active);
            if !active || player.is_some_and(|p| attempted.contains(&p)) {
                self.room.exclude(person.phone);
            }
        }
    }

    fn publish(&mut self) {
        self.state.pack_title = self.pack.as_ref().map(|p| p.title.clone());
        self.state.round_count = self.pack.as_ref().map_or(0, round_count);
        self.state.game = self.game.as_ref().map(|g| g.state().clone());
        self.state.players = match &self.game {
            None => (self.people.iter())
                .map(|p| SessionPlayer {
                    id: PlayerId(p.phone.0),
                    name: p.name.clone(),
                    connected: p.connected,
                })
                .collect(),
            Some(_) => (self.seats.iter())
                .map(|s| SessionPlayer {
                    id: s.player,
                    name: s.name.clone(),
                    connected: self
                        .people
                        .iter()
                        .any(|p| Some(p.phone) == s.phone && p.connected),
                })
                .collect(),
        };
        self.publish.send_if_modified(|current| {
            let changed = *current != self.state;
            if changed {
                current.clone_from(&self.state);
            }
            changed
        });
    }
}

fn field_command(field: Field, value: String) -> Option<PlayerCommand> {
    Some(match field {
        Field::Bid => PlayerCommand::Bid {
            bid: Bid::Amount(value.parse().ok()?),
        },
        Field::FinalBet => PlayerCommand::FinalBet {
            amount: value.parse().ok()?,
        },
        Field::Answer => PlayerCommand::Answer { text: value },
        Field::BidFor(_) | Field::Score(_) => return None,
    })
}
