//! Contents of a `.siq` in one shape, whatever the file version.
//!
//! Old versions (3 and 4) are upgraded to version 5 concepts by the same rules as in SIGame
//! (`Question.Upgrade` in SIPackages).

use std::time::Duration;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Package {
    pub name: String,
    /// Format version stated in the file.
    pub version: f64,
    pub date: String,
    pub publisher: String,
    pub contact_uri: String,
    /// Age restriction in free form, for example "12+".
    pub restriction: String,
    pub language: String,
    pub difficulty: Option<u32>,
    pub logo: Option<MediaSource>,
    pub tags: Vec<String>,
    pub info: Info,
    pub rounds: Vec<Round>,
}

/// Info that a pack, a round, a theme and a question can all have in SIGame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    pub authors: Vec<String>,
    pub sources: Vec<String>,
    pub comments: String,
    /// Comment that only the host sees.
    pub showman_comments: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Round {
    pub name: String,
    pub kind: RoundKind,
    pub info: Info,
    pub themes: Vec<Theme>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoundKind {
    Table,
    Final,
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    pub info: Info,
    /// `None` is an empty board cell (price -1 in SIGame).
    pub questions: Vec<Option<Question>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub price: i64,
    pub kind: QuestionKind,
    pub info: Info,
    pub body: Vec<ContentItem>,
    /// What to show along with the answer. Empty if only the text is shown.
    pub answer_content: Vec<ContentItem>,
    pub answer_type: AnswerType,
    pub right: Vec<String>,
    pub wrong: Vec<String>,
    /// Time to answer, if the author has set one.
    pub answer_duration: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionKind {
    /// Default for its round: with a button on the board, with everyone's stakes in the final.
    Default,
    /// Auction: the highest bidder answers.
    Stake,
    /// Everyone makes a hidden stake and answers.
    StakeAll,
    /// Known as "cat in a bag" in the Russian show.
    Secret(Secret),
    /// The chooser answers; a right answer gives double price, a wrong one costs nothing.
    NoRisk,
    /// Everyone answers for the question price.
    ForAll,
    /// Type unknown to SIGame, which leaves playing it to the host.
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Secret {
    /// Empty if the theme does not change.
    pub theme: String,
    pub price: SecretPrice,
    pub can_give_self: bool,
    pub reveal: SecretReveal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretReveal {
    /// Theme and price are announced before the question is given away.
    BeforeGiving,
    AfterGiving,
    /// No question is asked, the receiver just takes the price.
    NoQuestion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretPrice {
    Fixed(i64),
    /// Choice between the lowest and the highest price of the round.
    RoundMinOrMax,
    /// Choice from `min` to `max` in increments of `step`, which is always positive.
    Range {
        min: i64,
        max: i64,
        step: i64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnswerType {
    Text,
    /// Choice of an option; `right` holds the label of the correct one.
    Select(Vec<AnswerOption>),
    Number {
        deviation: f64,
    },
    /// Point on a picture, its coordinates are in `right`.
    Point {
        deviation: f64,
    },
    /// An HTML page from the pack handles the answer.
    Client,
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnswerOption {
    pub label: String,
    pub content: ContentItem,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContentItem {
    pub content: Content,
    pub placement: Placement,
    /// How long to show it, if the author has set the time.
    pub duration: Option<Duration>,
    /// Whether to finish before showing the next item. If not, they are shown together.
    pub wait_for_finish: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    Media {
        kind: MediaKind,
        source: MediaSource,
    },
    Unknown {
        kind: String,
        value: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Image,
    Audio,
    Video,
    Html,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MediaSource {
    /// File name inside the archive. Untrusted: it must never become a path on disk.
    Archive(String),
    /// Internet link.
    External(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    Screen,
    /// Spoken by the host.
    Replic,
    Background,
    Unknown(String),
}
