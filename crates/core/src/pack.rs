use std::collections::HashSet;
use std::fmt;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use crate::{Rules, Timers};

/// Format version this build understands.
pub const FORMAT: u32 = 2;

/// Allowed length of any timer.
const SECONDS: std::ops::RangeInclusive<f64> = 0.1..=86_400.0;

/// Question pack. The format is described in `docs/pack-format.md`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    pub format: u32,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub rules: Rules,
    pub rounds: Vec<Round>,
    #[serde(default, rename = "final", skip_serializing_if = "Option::is_none")]
    pub final_round: Option<Final>,
    /// Themes for tiebreaks between tied leaders, one per tiebreak.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiebreak: Vec<Theme>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Round {
    pub name: String,
    /// Question prices in order. Defaults to 100, 200, 300… in the first round,
    /// 200, 400, 600… in the second and so on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prices: Option<Vec<i64>>,
    pub themes: Vec<Theme>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Final {
    /// A final theme has exactly one question.
    pub themes: Vec<Theme>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Question {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "Media::is_empty")]
    pub media: Media,
    pub answer: String,
    /// Other answers that may be accepted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accept: Vec<String>,
    /// Note on the answer, shown to everyone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// What to show along with the answer.
    #[serde(skip_serializing_if = "Media::is_empty")]
    pub answer_media: Media,
    /// Hint only the host can see.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_note: Option<String>,
    /// Own price instead of the one from `prices`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<i64>,
    #[serde(rename = "type")]
    pub kind: QuestionType,
    /// Seconds to think over this question instead of the time from the rules.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    /// Theme of the cat in the bag, if it differs from the one on the board.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cat_theme: Option<String>,
    /// Price of the cat in the bag. Without it the player picks the round's lowest or highest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cat_price: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionType {
    #[default]
    Normal,
    /// Cat in the bag.
    Cat,
    Auction,
}

/// File paths relative to the pack folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Media {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
}

impl Question {
    /// Seconds it takes to read the question from the screen or to listen to the host.
    pub fn reading_time(&self) -> f64 {
        let text = match self.text.trim().chars().count() {
            0 => 0.0,
            length => 2.0 + length as f64 / 15.0,
        };
        let image = if self.media.image.is_some() { 3.0 } else { 0.0 };
        text + image
    }

    fn files(&self) -> impl Iterator<Item = &str> {
        self.media.files().chain(self.answer_media.files())
    }
}

impl Media {
    /// Whether there is something that plays for a while.
    pub fn has_clip(&self) -> bool {
        self.audio.is_some() || self.video.is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.files().next().is_none()
    }

    pub fn files(&self) -> impl Iterator<Item = &str> {
        [&self.image, &self.audio, &self.video]
            .into_iter()
            .filter_map(|file| file.as_deref())
    }
}

/// Part of a pack, so that an editor can jump to it. Indices are zero-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Location {
    pub section: Section,
    /// Set only for [`Section::Rounds`].
    pub round: Option<usize>,
    pub theme: Option<usize>,
    pub question: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    /// Title, format version and rules.
    Pack,
    Rounds,
    Final,
    Tiebreak,
}

/// A content error: where it is and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub at: Location,
    /// The same location as text for people.
    pub place: String,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.message)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("не удалось прочитать пак: {0}")]
    Io(#[from] std::io::Error),
    /// Invalid YAML, an unknown or a missing field; the text includes line and column.
    #[error("ошибка в разметке пака: {0}")]
    Syntax(String),
    #[error("в паке есть ошибки:\n{}", .0.iter().map(|p| format!("  {p}")).collect::<Vec<_>>().join("\n"))]
    Invalid(Vec<Problem>),
}

impl Pack {
    /// Parses and validates a pack. Does not check that media files exist.
    pub fn from_yaml(source: &str) -> Result<Self, PackError> {
        let pack = Self::parse(source)?;
        into_result(pack.problems())?;
        Ok(pack)
    }

    /// Loads a pack from a file or from a folder with `pack.yaml` and checks
    /// that all its media files are in place.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, PackError> {
        let path = path.as_ref();
        let file = if path.is_dir() {
            path.join("pack.yaml")
        } else {
            path.to_path_buf()
        };
        let pack = Self::parse(&std::fs::read_to_string(&file)?)?;
        into_result(pack.problems_in(file.parent().unwrap_or(Path::new(""))))?;
        Ok(pack)
    }

    /// Parses a pack without validating its content: an unfinished pack is fine.
    /// Packs of older formats are brought up to date.
    pub fn parse(source: &str) -> Result<Self, PackError> {
        let mut pack: Self =
            serde_saphyr::from_str(source).map_err(|e| PackError::Syntax(e.to_string()))?;
        if pack.format == 1 {
            pack.format = FORMAT;
            // The editor wrote out every default. Three seconds were enough only
            // while the host opened the buttons after reading.
            if pack.rules.timers.buzz == Some(3.0) {
                pack.rules.timers.buzz = Timers::default().buzz;
            }
        }
        Ok(pack)
    }

    pub fn to_yaml(&self) -> Result<String, PackError> {
        serde_saphyr::to_string(self).map_err(|e| PackError::Syntax(e.to_string()))
    }

    /// All content errors plus media files missing from the pack folder.
    pub fn problems_in(&self, folder: &Path) -> Vec<Problem> {
        let mut out = self.problems();
        self.each_question(|spot, question| {
            for media in question.files() {
                if is_local(media) && !folder.join(media).is_file() {
                    out.push(spot.problem(format!("нет файла «{media}»")));
                }
            }
        });
        out
    }

    /// All content errors, not just the first one.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        if self.format != FORMAT {
            out.push(Spot::pack("format").problem(format!(
                "версия {} не поддерживается, нужна {FORMAT}",
                self.format
            )));
        }
        if self.title.trim().is_empty() {
            out.push(Spot::pack("title").problem("пустое название"));
        }
        self.rule_problems(&mut out);
        if self.rounds.is_empty() {
            out.push(Spot::pack("rounds").problem("нужен хотя бы один раунд"));
        }
        for (index, round) in self.rounds.iter().enumerate() {
            let spot = Spot::round(index);
            if round.name.trim().is_empty() {
                out.push(spot.problem("пустое название"));
            }
            for price in round.prices.iter().flatten() {
                if *price <= 0 {
                    out.push(spot.problem(format!("цена {price} должна быть больше нуля")));
                }
            }
            theme_problems(&spot, &round.themes, round.prices.as_deref(), &mut out);
        }
        if let Some(last) = &self.final_round {
            let spot = Spot::section(Section::Final, "финал");
            theme_problems(&spot, &last.themes, None, &mut out);
            for (index, theme) in last.themes.iter().enumerate() {
                let spot = spot.theme(index, theme);
                if theme.questions.len() > 1 {
                    out.push(spot.problem("в финальной теме должен быть один вопрос"));
                }
                if theme.questions.iter().any(|q| q.price.is_some()) {
                    out.push(spot.problem("в финале цен нет, игроки делают ставки"));
                }
            }
        }
        if !self.tiebreak.is_empty() {
            let spot = Spot::section(Section::Tiebreak, "перестрелка");
            theme_problems(&spot, &self.tiebreak, None, &mut out);
        }
        self.each_question(|spot, question| question_problems(spot, question, &mut out));
        out
    }

    fn rule_problems(&self, out: &mut Vec<Problem>) {
        for (name, value) in self.rules.timers.named() {
            if value.is_some_and(|v| !SECONDS.contains(&v)) {
                out.push(
                    Spot::pack(&format!("rules.timers.{name}"))
                        .problem("нужно число секунд от 0.1 до 86400 или null"),
                );
            }
        }
        if self.rules.auction_step.is_some_and(|step| step <= 0) {
            out.push(Spot::pack("rules.auction_step").problem("шаг должен быть больше нуля"));
        }
    }

    fn each_question(&self, mut visit: impl FnMut(&Spot, &Question)) {
        let rounds = self.rounds.iter().enumerate();
        let rounds = rounds.map(|(i, round)| (Spot::round(i), &round.themes));
        let last = self.final_round.iter();
        let last = last.map(|f| (Spot::section(Section::Final, "финал"), &f.themes));
        let tiebreak = Spot::section(Section::Tiebreak, "перестрелка");
        for (spot, themes) in rounds.chain(last).chain([(tiebreak, &self.tiebreak)]) {
            for (t, theme) in themes.iter().enumerate() {
                let spot = spot.theme(t, theme);
                for (q, question) in theme.questions.iter().enumerate() {
                    visit(&spot.question(q), question);
                }
            }
        }
    }
}

/// Location being checked, together with its text.
struct Spot {
    at: Location,
    place: String,
}

impl Spot {
    fn section(section: Section, place: &str) -> Self {
        Self {
            at: Location {
                section,
                round: None,
                theme: None,
                question: None,
            },
            place: place.to_owned(),
        }
    }

    fn pack(field: &str) -> Self {
        Self::section(Section::Pack, field)
    }

    fn round(index: usize) -> Self {
        let mut spot = Self::section(Section::Rounds, &format!("раунд {}", index + 1));
        spot.at.round = Some(index);
        spot
    }

    fn theme(&self, index: usize, theme: &Theme) -> Self {
        Self {
            at: Location {
                theme: Some(index),
                ..self.at
            },
            place: format!("{}, тема {} «{}»", self.place, index + 1, theme.name),
        }
    }

    fn question(&self, index: usize) -> Self {
        Self {
            at: Location {
                question: Some(index),
                ..self.at
            },
            place: format!("{}, вопрос {}", self.place, index + 1),
        }
    }

    fn problem(&self, message: impl Into<String>) -> Problem {
        Problem {
            at: self.at,
            place: self.place.clone(),
            message: message.into(),
        }
    }
}

impl Round {
    /// Question price, given `prices`, its own price and the zero-based round index.
    pub fn price(&self, round_index: usize, theme: usize, question: usize) -> i64 {
        let default = || 100 * (round_index as i64 + 1) * (question as i64 + 1);
        self.themes[theme].questions[question]
            .price
            .or_else(|| self.prices.as_ref()?.get(question).copied())
            .unwrap_or_else(default)
    }
}

fn into_result(problems: Vec<Problem>) -> Result<(), PackError> {
    if problems.is_empty() {
        Ok(())
    } else {
        Err(PackError::Invalid(problems))
    }
}

fn theme_problems(spot: &Spot, themes: &[Theme], prices: Option<&[i64]>, out: &mut Vec<Problem>) {
    if themes.is_empty() {
        out.push(spot.problem("нет ни одной темы"));
    }
    let mut names = HashSet::new();
    for (index, theme) in themes.iter().enumerate() {
        let spot = spot.theme(index, theme);
        if theme.name.trim().is_empty() {
            out.push(spot.problem("пустое название"));
        } else if !names.insert(theme.name.trim().to_lowercase()) {
            out.push(spot.problem("тема с таким названием уже есть"));
        }
        if theme.questions.is_empty() {
            out.push(spot.problem("нет вопросов"));
        }
        if let Some(prices) = prices {
            let unpriced = theme
                .questions
                .iter()
                .skip(prices.len())
                .any(|q| q.price.is_none());
            if unpriced {
                out.push(spot.problem(format!(
                    "вопросов {}, а цен в prices только {}",
                    theme.questions.len(),
                    prices.len()
                )));
            }
        }
    }
}

fn question_problems(spot: &Spot, q: &Question, out: &mut Vec<Problem>) {
    if q.text.trim().is_empty() && q.media.is_empty() {
        out.push(spot.problem("нет ни текста, ни файла вопроса"));
    }
    if q.answer.trim().is_empty() {
        out.push(spot.problem("нет ответа"));
    }
    for (name, price) in [("price", q.price), ("cat_price", q.cat_price)] {
        if price.is_some_and(|p| p <= 0) {
            out.push(spot.problem(format!("{name} должна быть больше нуля")));
        }
    }
    if q.time.is_some_and(|t| !SECONDS.contains(&t)) {
        out.push(spot.problem("time: нужно число секунд от 0.1 до 86400"));
    }
    if spot.at.section != Section::Rounds && q.kind != QuestionType::Normal {
        out.push(spot.problem("спецвопросы бывают только в обычных раундах"));
    }
    if q.kind != QuestionType::Cat && (q.cat_theme.is_some() || q.cat_price.is_some()) {
        out.push(spot.problem("cat_theme и cat_price работают только с type: cat"));
    }
    for file in q.files() {
        if !is_local(file) {
            out.push(spot.problem(format!("путь «{file}» должен вести внутрь папки пака")));
        }
    }
}

/// Packs may come from strangers, so media must not escape the pack folder.
fn is_local(file: &str) -> bool {
    !file.is_empty()
        && !file.contains(['\\', ':'])
        && Path::new(file)
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}
