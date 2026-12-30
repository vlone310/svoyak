use serde::{Deserialize, Serialize};

use crate::{PlayerId, QuestionType};

/// What a player can do. Who acts is passed to [`Game::player`](crate::Game::player).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlayerCommand {
    /// Pick a question; theme and question indices are zero-based.
    Choose {
        theme: usize,
        question: usize,
    },
    /// Press the button.
    Buzz,
    /// Hand over the cat in the bag.
    GiveCat {
        to: PlayerId,
    },
    SetCatPrice {
        price: i64,
    },
    Bid {
        bid: Bid,
    },
    /// Typed answer: required in the final, optional in rounds, where players may speak.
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

/// What the host can do. To act for a player, the host uses [`Game::player`](crate::Game::player).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostCommand {
    /// Move on: end the round intro, stop the clip and start the timer, open the
    /// buttons early, close an unanswered question or dismiss the revealed answer.
    Continue,
    /// Accept or reject the answer.
    Judge {
        correct: bool,
    },
    /// Correct an earlier verdict while the right answer is on screen.
    Rejudge {
        attempt: usize,
        correct: bool,
    },
    /// Drop the question and undo the points it changed.
    CancelQuestion,
    /// Set who picks the next question.
    SetChooser {
        player: PlayerId,
    },
    SetScore {
        player: PlayerId,
        score: i64,
    },
    /// End the round early.
    EndRound,
    Pause,
    Resume,
}

/// What happened. Meant for sounds and animations; events never carry secrets.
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
    /// The buttons work again after a wrong answer or for the first time after reading.
    /// Without false starts they are open from [`Event::QuestionShown`].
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
    /// Answer time is up, the host decides.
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
