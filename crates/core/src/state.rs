//! Состояние партии. Всё, что лежит в [`GameState`], можно показывать всем.

use serde::{Deserialize, Serialize};

use crate::{HostCommand, Media, QuestionType};

/// Номер игрока; его назначает тот, кто создаёт партию.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlayerId(pub u32);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameState {
    pub title: String,
    pub players: Vec<PlayerState>,
    pub round: RoundInfo,
    /// Табло текущего раунда; в финале пустое.
    pub board: Vec<BoardTheme>,
    /// Кто выбирает вопрос сейчас или выбрал текущий.
    pub chooser: PlayerId,
    pub phase: Phase,
    /// Таймер текущей фазы. Стоит на нуле, если время вышло, а решает ведущий.
    pub timer: Option<Timer>,
    pub round_timer: Option<Timer>,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerState {
    pub id: PlayerId,
    pub name: String,
    pub score: i64,
    /// Участвует ли в текущем раунде: в финал и перестрелку проходят не все.
    pub active: bool,
    /// Сколько ещё заблокирована кнопка после фальстарта.
    pub locked_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundInfo {
    /// Номер среди всех раундов партии, с нуля.
    pub index: usize,
    pub name: String,
    pub kind: RoundKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundKind {
    Normal,
    Final,
    Tiebreak,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardTheme {
    pub name: String,
    pub comment: Option<String>,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub price: i64,
    pub played: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timer {
    pub remaining_ms: u64,
    pub total_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Phase {
    RoundIntro,
    Choosing {
        player: PlayerId,
    },
    /// Кот в мешке: `from` решает, кому его отдать.
    CatRecipient {
        from: PlayerId,
        theme: String,
        candidates: Vec<PlayerId>,
    },
    CatPrice {
        player: PlayerId,
        theme: String,
        options: Vec<i64>,
    },
    Auction(Auction),
    /// Вопрос на экране, кнопки закрыты. Если `answerer` задан, отвечает только он.
    Reading {
        question: QuestionView,
        answerer: Option<PlayerId>,
    },
    Buzzing {
        question: QuestionView,
        /// Кто уже ответил неверно.
        attempted: Vec<PlayerId>,
    },
    Answering {
        question: QuestionView,
        player: PlayerId,
        /// Ответ текстом, если игрок его прислал.
        given: Option<String>,
        queue: Vec<PlayerId>,
    },
    /// Правильный ответ открыт всем.
    Reveal {
        question: QuestionView,
        answer: String,
        answer_media: Media,
        comment: Option<String>,
        attempts: Vec<Attempt>,
    },
    FinalThemes {
        player: PlayerId,
        themes: Vec<FinalTheme>,
    },
    FinalBets {
        theme: String,
        waiting: Vec<PlayerId>,
    },
    FinalAnswers {
        question: QuestionView,
        waiting: Vec<PlayerId>,
    },
    /// Ведущий оценивает ответы финалистов по одному.
    FinalJudging {
        question: QuestionView,
        player: PlayerId,
        given: String,
    },
    GameOver {
        winners: Vec<PlayerId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Auction {
    pub theme: String,
    /// Чей ход.
    pub turn: PlayerId,
    pub leader: Option<PlayerId>,
    pub high_bid: i64,
    pub all_in: bool,
    /// Наименьшая ставка числом; `None`, если остаётся только ва-банк.
    pub min_bid: Option<i64>,
    pub step: i64,
    pub can_pass: bool,
    pub can_all_in: bool,
    /// Кто выбыл из торгов.
    pub out: Vec<PlayerId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionView {
    pub theme: String,
    /// Сколько очков разыгрывается; в финале у каждого своя ставка.
    pub price: Option<i64>,
    pub kind: QuestionType,
    pub text: String,
    pub media: Media,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub player: PlayerId,
    pub correct: bool,
    pub stake: i64,
    /// На сколько изменился счёт.
    pub delta: i64,
    pub given: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalTheme {
    pub name: String,
    pub removed: bool,
}

/// Состояние для экрана ведущего: общее плюс то, что игрокам видеть нельзя.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostState {
    pub game: GameState,
    /// Известен с момента выбора вопроса.
    pub answer: Option<AnswerKey>,
    pub final_sheets: Vec<FinalSheet>,
    /// Команды, которые сейчас сработают; их можно отправить как есть.
    /// `SetScore` и `SetChooser` сюда не входят: им нужен выбор ведущего.
    pub actions: Vec<HostCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerKey {
    pub text: String,
    pub answer: String,
    pub accept: Vec<String>,
    pub comment: Option<String>,
    pub host_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalSheet {
    pub player: PlayerId,
    pub bet: Option<i64>,
    pub answer: Option<String>,
}
