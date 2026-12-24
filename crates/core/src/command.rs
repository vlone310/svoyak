use serde::{Deserialize, Serialize};

use crate::{PlayerId, QuestionType};

/// Что может сделать игрок. Кто именно, передаётся в [`Game::player`](crate::Game::player).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlayerCommand {
    /// Выбрать вопрос; номера темы и вопроса с нуля.
    Choose {
        theme: usize,
        question: usize,
    },
    /// Нажать кнопку.
    Buzz,
    /// Отдать кота в мешке.
    GiveCat {
        to: PlayerId,
    },
    SetCatPrice {
        price: i64,
    },
    Bid {
        bid: Bid,
    },
    /// Ответ текстом: обязателен в финале, в раундах можно отвечать вслух.
    Answer {
        text: String,
    },
    RemoveFinalTheme {
        theme: usize,
    },
    FinalBet {
        amount: i64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bid {
    Amount(i64),
    AllIn,
    Pass,
}

/// Что может сделать ведущий. За игрока он ходит через [`Game::player`](crate::Game::player).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostCommand {
    /// Идти дальше: закончить заставку, открыть кнопки после чтения,
    /// закрыть вопрос без ответа или убрать показанный ответ.
    Continue,
    /// Засчитать или не засчитать ответ.
    Judge {
        correct: bool,
    },
    /// Исправить своё решение, пока открыт правильный ответ.
    Rejudge {
        attempt: usize,
        correct: bool,
    },
    /// Снять вопрос; очки за него возвращаются.
    CancelQuestion,
    /// Назначить, кто выбирает вопрос.
    SetChooser {
        player: PlayerId,
    },
    SetScore {
        player: PlayerId,
        score: i64,
    },
    /// Закончить раунд досрочно.
    EndRound,
    Pause,
    Resume,
}

/// Что произошло. Подходит для звуков и анимаций; секретов в событиях нет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    RoundStarted {
        index: usize,
    },
    QuestionChosen {
        theme: usize,
        question: usize,
        kind: QuestionType,
    },
    CatGiven {
        from: PlayerId,
        to: PlayerId,
    },
    BidMade {
        player: PlayerId,
        bid: Bid,
    },
    AuctionWon {
        player: PlayerId,
        amount: i64,
    },
    QuestionShown,
    ButtonsOpened,
    FalseStart {
        player: PlayerId,
    },
    Buzzed {
        player: PlayerId,
    },
    Queued {
        player: PlayerId,
    },
    /// Время на ответ вышло, решает ведущий.
    TimeUp {
        player: PlayerId,
    },
    Judged {
        player: PlayerId,
        correct: bool,
    },
    ScoreChanged {
        player: PlayerId,
        delta: i64,
        score: i64,
    },
    AnswerRevealed,
    QuestionCancelled,
    RoundTimeUp,
    FinalThemeRemoved {
        theme: usize,
    },
    FinalBetPlaced {
        player: PlayerId,
    },
    FinalAnswerGiven {
        player: PlayerId,
    },
    GameOver {
        winners: Vec<PlayerId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    #[error("для партии нужен хотя бы один игрок, и номера игроков не должны повторяться")]
    BadPlayers,
    #[error("в паке есть ошибки, партию начать нельзя")]
    BadPack,
    #[error("такого игрока нет в партии")]
    UnknownPlayer,
    #[error("сейчас этого сделать нельзя")]
    WrongPhase,
    #[error("сейчас ход другого игрока")]
    NotYourTurn,
    #[error("игра на паузе")]
    Paused,
    #[error("кнопка заблокирована после фальстарта")]
    Locked,
    #[error("на этот вопрос вы уже отвечали")]
    AlreadyAnswered,
    #[error("такого вопроса или темы нет, либо они уже сыграны")]
    Unavailable,
    #[error("этому игроку нельзя отдать кота в мешке")]
    BadRecipient,
    #[error("такая ставка не подходит")]
    BadBid,
}
