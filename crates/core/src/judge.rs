use crate::Question;

/// A judge's decision on an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ruling {
    Correct,
    Wrong,
    /// The judge does not decide: the game waits for [`HostCommand::Judge`](crate::HostCommand::Judge).
    AskHost,
}

/// A way of judging. Called when a player sends a typed answer;
/// spoken answers are always judged by the host.
pub trait Judge: Send + Sync {
    fn rule(&self, question: &Question, answer: &str) -> Ruling;
}

/// The host judges every answer.
#[derive(Debug, Clone, Copy, Default)]
pub struct HostJudge;

impl Judge for HostJudge {
    fn rule(&self, _question: &Question, _answer: &str) -> Ruling {
        Ruling::AskHost
    }
}
