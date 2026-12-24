//! Screens the app shows on phones instead of the buzzer and on
//! the host's device.

use serde::{Deserialize, Serialize};

/// The host's screen. Players never receive it, so it may contain the answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostPanel {
    pub title: String,
    pub question: String,
    pub answer: String,
    pub note: String,
    pub actions: Vec<PanelAction>,
    /// More buttons in groups, for example the board with prices.
    pub sections: Vec<PanelSection>,
    pub input: Option<PanelInput>,
}

/// A player's screen, replaces the buzzer. Only this player sees it.
/// Without buttons and input it is just a message.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerPanel {
    pub title: String,
    pub note: String,
    pub sections: Vec<PanelSection>,
    pub input: Option<PanelInput>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PanelSection {
    pub title: String,
    pub actions: Vec<PanelAction>,
}

/// A button. The app makes up the `id` and gets it back in an event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelAction {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub style: ActionStyle,
    /// A question the phone asks before sending.
    #[serde(default)]
    pub confirm: Option<String>,
}

impl PanelAction {
    pub fn new(id: impl Into<String>, label: impl Into<String>, style: ActionStyle) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            style,
            confirm: None,
        }
    }

    pub fn confirmed(mut self, question: impl Into<String>) -> Self {
        self.confirm = Some(question.into());
        self
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionStyle {
    #[default]
    Plain,
    Primary,
    Correct,
    Wrong,
}

/// An input field with a submit button.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelInput {
    pub id: String,
    pub label: String,
    pub submit: String,
    pub kind: InputKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputKind {
    /// Text that is typed but not submitted arrives as
    /// [`RoomEvent::PlayerDraft`](crate::RoomEvent::PlayerDraft).
    Text {
        max_chars: usize,
    },
    Number {
        min: i64,
        max: i64,
        step: i64,
    },
}

impl InputKind {
    fn accepts(self, value: &str) -> bool {
        match self {
            Self::Text { max_chars } => value.chars().count() <= max_chars,
            Self::Number { min, max, step } => value
                .parse::<i64>()
                .is_ok_and(|v| (min..=max).contains(&v) && (v - min) % step.max(1) == 0),
        }
    }
}

/// Whether the screen has this button (no `value`) or a field that takes `value`.
pub(crate) fn offers<'a>(
    mut actions: impl Iterator<Item = &'a PanelAction>,
    input: Option<&PanelInput>,
    id: &str,
    value: Option<&str>,
) -> bool {
    match value {
        None => actions.any(|a| a.id == id),
        Some(value) => input.is_some_and(|i| i.id == id && i.kind.accepts(value)),
    }
}

impl HostPanel {
    pub(crate) fn offers(&self, id: &str, value: Option<&str>) -> bool {
        let grouped = self.sections.iter().flat_map(|s| &s.actions);
        offers(
            self.actions.iter().chain(grouped),
            self.input.as_ref(),
            id,
            value,
        )
    }
}

impl PlayerPanel {
    pub(crate) fn offers(&self, id: &str, value: Option<&str>) -> bool {
        let actions = self.sections.iter().flat_map(|s| &s.actions);
        offers(actions, self.input.as_ref(), id, value)
    }
}
