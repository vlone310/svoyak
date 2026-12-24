//! Messages between a phone and the server: JSON in WebSocket text frames.
//! All moments are milliseconds since the server started.

use std::time::Duration;

use serde::{Deserialize, Serialize, Serializer};

use crate::{
    PlayerId,
    panel::{HostPanel, PlayerPanel},
    room::{PhaseView, PlayerView},
};

pub fn as_millis<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64(d.as_secs_f64() * 1000.0)
}

pub fn as_millis_opt<S: Serializer>(d: &Option<Duration>, s: S) -> Result<S::Ok, S::Error> {
    match d {
        Some(d) => as_millis(d, s),
        None => s.serialize_none(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// The first message. `token` returns the player to their place after a drop.
    Join {
        name: String,
        token: Option<String>,
    },
    /// The host's first message; the key comes from the link.
    JoinHost {
        key: String,
    },
    /// The host used a button or a field of the panel numbered `revision`.
    HostAction {
        id: String,
        value: Option<String>,
        revision: u64,
    },
    /// The same for a player.
    PlayerAction {
        id: String,
        value: Option<String>,
        revision: u64,
    },
    /// Text that is typed but not sent yet.
    PlayerDraft {
        id: String,
        value: String,
        revision: u64,
    },
    /// `at` is the moment of the press in server time.
    Press {
        at: Option<f64>,
    },
    /// Clock sync: the server returns `t0` along with its own time.
    Sync {
        t0: f64,
    },
    Leave,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Welcome {
        player: PlayerId,
        name: String,
        token: String,
    },
    WelcomeHost,
    JoinError {
        reason: JoinError,
    },
    Sync {
        t0: f64,
        #[serde(serialize_with = "as_millis")]
        server: Duration,
    },
    /// A full snapshot; nothing else is needed after a reconnect.
    State {
        phase: PhaseView,
        you: You,
        players: Vec<PlayerView>,
        panel: Option<PlayerPanel>,
        revision: u64,
    },
    /// Sent only to the host: it contains the correct answer.
    HostState {
        phase: PhaseView,
        players: Vec<PlayerView>,
        panel: HostPanel,
        revision: u64,
    },
    /// The server closes the connection; the phone must not reconnect.
    Bye {
        reason: ByeReason,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct You {
    #[serde(serialize_with = "as_millis_opt")]
    pub locked_until: Option<Duration>,
    pub excluded: bool,
    pub pressed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinError {
    NameEmpty,
    NameTooLong,
    NameTaken,
    RoomFull,
    WrongKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ByeReason {
    /// The same player or the host joined from another tab.
    Replaced,
    Removed,
    RoomClosed,
}
