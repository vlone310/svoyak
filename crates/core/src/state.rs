//! Game state. Everything inside [`GameState`] is safe to show to everyone.

use serde::{Deserialize, Serialize};

use crate::{HostCommand, Media, QuestionType};

/// Player number, assigned by whoever creates the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlayerId(pub u32);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameState {
    pub title: String,
    pub players: Vec<PlayerState>,
    pub round: RoundInfo,
    /// Board of the current round; empty in the final.
    pub board: Vec<BoardTheme>,
    /// Who is picking a question now or picked the current one.
    pub chooser: PlayerId,
    pub phase: Phase,
    /// Timer of the current phase. Stays at zero when time is up but the host decides.
    pub timer: Option<Timer>,
    pub round_timer: Option<Timer>,
    pub paused: bool,
    /// The question's clip is playing: the phase timer starts when the screen
    /// reports the end with [`Game::media_finished`](crate::Game::media_finished).
    pub media_playing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerState {
    pub id: PlayerId,
    pub name: String,
    pub score: i64,
    /// Whether the player takes part in this round: not everyone reaches the final or a tiebreak.
    pub active: bool,
    /// How long the button stays locked after a false start.
    pub locked_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundInfo {
    /// Zero-based index among all rounds of the game.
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
    /// Cat in the bag: `from` decides who gets it.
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
    /// The question is on screen, but it is too early to press.
    /// Happens only with [`Rules::false_starts`](crate::Rules::false_starts).
    Reading {
        question: QuestionView,
    },
    Buzzing {
        question: QuestionView,
        /// Who has already answered wrong.
        attempted: Vec<PlayerId>,
    },
    Answering {
        question: QuestionView,
        player: PlayerId,
        /// Typed answer, if the player sent one.
        given: Option<String>,
        /// Who has already answered wrong.
        attempted: Vec<PlayerId>,
        queue: Vec<PlayerId>,
    },
    /// The right answer is shown to everyone.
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
    /// The host judges the finalists' answers one by one.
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
    /// Whose turn it is.
    pub turn: PlayerId,
    pub leader: Option<PlayerId>,
    pub high_bid: i64,
    pub all_in: bool,
    /// Lowest numeric bid; `None` if only going all in is left.
    pub min_bid: Option<i64>,
    pub step: i64,
    pub can_pass: bool,
    pub can_all_in: bool,
    /// Who is out of the auction.
    pub out: Vec<PlayerId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionView {
    pub theme: String,
    /// Points at stake; in the final everyone has their own bet.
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
    /// How much the score changed.
    pub delta: i64,
    pub given: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalTheme {
    pub name: String,
    pub removed: bool,
}

/// State for the host's screen: the public part plus what players must not see.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostState {
    pub game: GameState,
    /// Known from the moment the question is picked.
    pub answer: Option<AnswerKey>,
    pub final_sheets: Vec<FinalSheet>,
    /// Commands that will work right now; they can be sent as is.
    /// `SetScore` and `SetChooser` are not listed: they need the host's input.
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
