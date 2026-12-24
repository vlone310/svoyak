use crate::Question;

/// Решение судьи об ответе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ruling {
    Correct,
    Wrong,
    /// Судья не решает сам: партия ждёт [`HostCommand::Judge`](crate::HostCommand::Judge).
    AskHost,
}

/// Способ судейства. Вызывается, когда игрок прислал ответ текстом;
/// устный ответ всегда оценивает ведущий.
pub trait Judge: Send + Sync {
    fn rule(&self, question: &Question, answer: &str) -> Ruling;
}

/// Все ответы оценивает ведущий.
#[derive(Debug, Clone, Copy, Default)]
pub struct HostJudge;

impl Judge for HostJudge {
    fn rule(&self, _question: &Question, _answer: &str) -> Ruling {
        Ruling::AskHost
    }
}
