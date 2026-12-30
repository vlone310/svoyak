use serde::{Deserialize, Serialize};

/// Game rules. A pack may set any field, the rest use defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub timers: Timers,
    /// Take points away for a wrong answer.
    pub wrong_answer_penalty: bool,
    /// Remember presses while another player is answering: after a wrong answer
    /// the next in the queue answers at once. On TV players press again.
    pub queue_presses: bool,
    /// Keep the buttons closed while the question is read or its clip plays,
    /// and lock the button of whoever presses too early. Off by default:
    /// players may press as soon as the question is on screen.
    pub false_starts: bool,
    /// Allow keeping the cat in the bag.
    pub cat_to_self: bool,
    /// Auction bid step. Defaults to the greatest common divisor of the round's prices.
    pub auction_step: Option<i64>,
    /// Who picks the first question in the second and later rounds.
    pub round_starter: RoundStarter,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            timers: Timers::default(),
            wrong_answer_penalty: true,
            queue_presses: false,
            false_starts: false,
            cat_to_self: false,
            auction_step: None,
            round_starter: RoundStarter::LowestScore,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundStarter {
    LowestScore,
    LastChooser,
}

/// Timers in seconds. `null` turns a timer off: the game waits for a player or the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Timers {
    /// Round intro.
    pub intro: Option<f64>,
    /// Picking a question; on timeout the first cheapest one is taken.
    pub choose: Option<f64>,
    /// Time to read the question, added to `buzz`, `answer` or `final_answer`.
    /// Unlike the other timers, `null` means that it depends on the question,
    /// see [`Question::reading_time`](crate::Question::reading_time).
    pub reading: Option<f64>,
    /// How long to think before pressing the button. Starts when the question
    /// has been read and its clip has ended.
    pub buzz: Option<f64>,
    /// Time to answer. On timeout the decision stays with the host.
    pub answer: Option<f64>,
    /// Showing the right answer; without a timer the host moves on.
    pub reveal: Option<f64>,
    /// Giving away the cat in the bag and choosing its price.
    pub cat: Option<f64>,
    /// One auction turn.
    pub auction: Option<f64>,
    /// Removing a theme in the final.
    pub final_theme: Option<f64>,
    /// Final bets.
    pub final_bet: Option<f64>,
    /// Final answers.
    pub final_answer: Option<f64>,
    /// Round length; on timeout the round ends after the current question.
    pub round: Option<f64>,
    /// Button lock for a false start.
    pub false_start: Option<f64>,
}

impl Default for Timers {
    fn default() -> Self {
        Self {
            intro: Some(5.0),
            choose: Some(30.0),
            reading: None,
            buzz: Some(10.0),
            answer: Some(10.0),
            reveal: None,
            cat: Some(20.0),
            auction: Some(20.0),
            final_theme: Some(20.0),
            final_bet: Some(30.0),
            final_answer: Some(30.0),
            round: None,
            false_start: Some(2.0),
        }
    }
}

impl Timers {
    pub(crate) fn named(&self) -> [(&'static str, Option<f64>); 13] {
        [
            ("intro", self.intro),
            ("choose", self.choose),
            ("reading", self.reading),
            ("buzz", self.buzz),
            ("answer", self.answer),
            ("reveal", self.reveal),
            ("cat", self.cat),
            ("auction", self.auction),
            ("final_theme", self.final_theme),
            ("final_bet", self.final_bet),
            ("final_answer", self.final_answer),
            ("round", self.round),
            ("false_start", self.false_start),
        ]
    }
}
