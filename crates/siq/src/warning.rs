use std::fmt;

use serde::Serialize;

/// What was not carried over exactly and where. Texts are ready to be shown to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    pub place: String,
    pub message: String,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.message)
    }
}

/// Place in the pack. Levels are filled from top to bottom.
#[derive(Debug, Clone, Default)]
pub(crate) struct Place {
    pub(crate) round: Option<String>,
    pub(crate) theme: Option<String>,
    pub(crate) price: Option<i64>,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(round) = &self.round else {
            return f.write_str("Пак");
        };
        // Rounds are often named just "1", which means little on its own.
        if round.chars().all(|c| c.is_ascii_digit()) {
            f.write_str("Раунд ")?;
        }
        f.write_str(round)?;
        if let Some(theme) = &self.theme {
            write!(f, ", «{theme}»")?;
        }
        if let Some(price) = self.price {
            write!(f, " за {price}")?;
        }
        Ok(())
    }
}

/// Collects warnings and remembers the current place.
#[derive(Debug, Default)]
pub(crate) struct Warnings {
    pub(crate) place: Place,
    pub(crate) list: Vec<Warning>,
}

impl Warnings {
    pub(crate) fn add(&mut self, message: impl Into<String>) {
        self.list.push(Warning {
            place: self.place.to_string(),
            message: message.into(),
        });
    }
}
