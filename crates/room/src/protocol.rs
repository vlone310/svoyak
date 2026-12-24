//! Сообщения между телефоном и сервером: JSON в текстовых кадрах WebSocket.
//! Все моменты времени — миллисекунды от запуска сервера.

use std::time::Duration;

use serde::{Deserialize, Serialize, Serializer};

use crate::{
    PlayerId,
    room::{HostPanel, PhaseView, PlayerView},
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
    /// Первое сообщение. `token` возвращает игрока на место после обрыва.
    Join {
        name: String,
        token: Option<String>,
    },
    /// Первое сообщение ведущего; ключ берётся из его ссылки.
    JoinHost {
        key: String,
    },
    /// Ведущий нажал кнопку панели с номером `revision`.
    HostAction {
        id: String,
        revision: u64,
    },
    /// `at` — момент нажатия в серверном времени.
    Press {
        at: Option<f64>,
    },
    /// Сверка часов: сервер вернёт `t0` вместе со своим временем.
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
    /// Полный снимок; после переподключения больше ничего не нужно.
    State {
        phase: PhaseView,
        you: You,
        players: Vec<PlayerView>,
    },
    /// Отправляется только ведущему: здесь правильный ответ.
    HostState {
        phase: PhaseView,
        players: Vec<PlayerView>,
        panel: HostPanel,
        revision: u64,
    },
    /// Сервер закрывает соединение, переподключаться не надо.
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
    /// Тот же игрок зашёл или ведущий зашёл с другой вкладки.
    Replaced,
    Removed,
    RoomClosed,
}
