use std::collections::HashSet;
use std::fmt;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use crate::Rules;

/// Format version this build understands.
const FORMAT: u32 = 1;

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
    fn files(&self) -> impl Iterator<Item = &str> {
        self.media.files().chain(self.answer_media.files())
    }
}

impl Media {
    pub fn is_empty(&self) -> bool {
        self.files().next().is_none()
    }

    pub fn files(&self) -> impl Iterator<Item = &str> {
        [&self.image, &self.audio, &self.video]
            .into_iter()
            .filter_map(|file| file.as_deref())
    }
}

/// A content error: where it is and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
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
        let root = file.parent().unwrap_or(Path::new(""));
        let mut problems = pack.problems();
        pack.each_question(|place, _, question| {
            for media in question.files() {
                if is_local(media) && !root.join(media).is_file() {
                    problems.push(problem(place, format!("нет файла «{media}»")));
                }
            }
        });
        into_result(problems)?;
        Ok(pack)
    }

    pub fn to_yaml(&self) -> Result<String, PackError> {
        serde_saphyr::to_string(self).map_err(|e| PackError::Syntax(e.to_string()))
    }

    fn parse(source: &str) -> Result<Self, PackError> {
        serde_saphyr::from_str(source).map_err(|e| PackError::Syntax(e.to_string()))
    }

    /// All content errors, not just the first one.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        if self.format != FORMAT {
            out.push(problem(
                "format",
                format!("версия {} не поддерживается, нужна {FORMAT}", self.format),
            ));
        }
        if self.title.trim().is_empty() {
            out.push(problem("title", "пустое название"));
        }
        self.rule_problems(&mut out);
        if self.rounds.is_empty() {
            out.push(problem("rounds", "нужен хотя бы один раунд"));
        }
        for (index, round) in self.rounds.iter().enumerate() {
            let place = format!("раунд {}", index + 1);
            if round.name.trim().is_empty() {
                out.push(problem(&place, "пустое название"));
            }
            for price in round.prices.iter().flatten() {
                if *price <= 0 {
                    out.push(problem(
                        &place,
                        format!("цена {price} должна быть больше нуля"),
                    ));
                }
            }
            theme_problems(&place, &round.themes, round.prices.as_deref(), &mut out);
        }
        if let Some(last) = &self.final_round {
            theme_problems("финал", &last.themes, None, &mut out);
            for (index, theme) in last.themes.iter().enumerate() {
                let place = theme_place("финал", index, theme);
                if theme.questions.len() > 1 {
                    out.push(problem(&place, "в финальной теме должен быть один вопрос"));
                }
                if theme.questions.iter().any(|q| q.price.is_some()) {
                    out.push(problem(&place, "в финале цен нет, игроки делают ставки"));
                }
            }
        }
        if !self.tiebreak.is_empty() {
            theme_problems("перестрелка", &self.tiebreak, None, &mut out);
        }
        self.each_question(|place, section, question| {
            question_problems(place, section, question, &mut out);
        });
        out
    }

    fn rule_problems(&self, out: &mut Vec<Problem>) {
        for (name, value) in self.rules.timers.named() {
            if value.is_some_and(|v| !(0.1..=86_400.0).contains(&v)) {
                out.push(problem(
                    &format!("rules.timers.{name}"),
                    "нужно число секунд от 0.1 до 86400 или null",
                ));
            }
        }
        if self.rules.auction_step.is_some_and(|step| step <= 0) {
            out.push(problem("rules.auction_step", "шаг должен быть больше нуля"));
        }
    }

    fn each_question(&self, mut visit: impl FnMut(&str, Section, &Question)) {
        let rounds = self
            .rounds
            .iter()
            .enumerate()
            .map(|(i, r)| (format!("раунд {}", i + 1), Section::Round, &r.themes));
        let last = self
            .final_round
            .iter()
            .map(|f| ("финал".to_owned(), Section::Final, &f.themes));
        let tiebreak = [("перестрелка".to_owned(), Section::Tiebreak, &self.tiebreak)];
        for (place, section, themes) in rounds.chain(last).chain(tiebreak) {
            for (t, theme) in themes.iter().enumerate() {
                for (q, question) in theme.questions.iter().enumerate() {
                    let place = format!("{}, вопрос {}", theme_place(&place, t, theme), q + 1);
                    visit(&place, section, question);
                }
            }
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

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Round,
    Final,
    Tiebreak,
}

fn problem(place: &str, message: impl Into<String>) -> Problem {
    Problem {
        place: place.to_owned(),
        message: message.into(),
    }
}

fn into_result(problems: Vec<Problem>) -> Result<(), PackError> {
    if problems.is_empty() {
        Ok(())
    } else {
        Err(PackError::Invalid(problems))
    }
}

fn theme_place(place: &str, index: usize, theme: &Theme) -> String {
    format!("{place}, тема {} «{}»", index + 1, theme.name)
}

fn theme_problems(place: &str, themes: &[Theme], prices: Option<&[i64]>, out: &mut Vec<Problem>) {
    if themes.is_empty() {
        out.push(problem(place, "нет ни одной темы"));
    }
    let mut names = HashSet::new();
    for (index, theme) in themes.iter().enumerate() {
        let place = theme_place(place, index, theme);
        if theme.name.trim().is_empty() {
            out.push(problem(&place, "пустое название"));
        } else if !names.insert(theme.name.trim().to_lowercase()) {
            out.push(problem(&place, "тема с таким названием уже есть"));
        }
        if theme.questions.is_empty() {
            out.push(problem(&place, "нет вопросов"));
        }
        if let Some(prices) = prices {
            let unpriced = theme
                .questions
                .iter()
                .skip(prices.len())
                .any(|q| q.price.is_none());
            if unpriced {
                out.push(problem(
                    &place,
                    format!(
                        "вопросов {}, а цен в prices только {}",
                        theme.questions.len(),
                        prices.len()
                    ),
                ));
            }
        }
    }
}

fn question_problems(place: &str, section: Section, q: &Question, out: &mut Vec<Problem>) {
    if q.text.trim().is_empty() && q.media.is_empty() {
        out.push(problem(place, "нужен text или media"));
    }
    if q.answer.trim().is_empty() {
        out.push(problem(place, "нет ответа (answer)"));
    }
    for (name, price) in [("price", q.price), ("cat_price", q.cat_price)] {
        if price.is_some_and(|p| p <= 0) {
            out.push(problem(place, format!("{name} должна быть больше нуля")));
        }
    }
    if section != Section::Round && q.kind != QuestionType::Normal {
        out.push(problem(
            place,
            "спецвопросы бывают только в обычных раундах",
        ));
    }
    if q.kind != QuestionType::Cat && (q.cat_theme.is_some() || q.cat_price.is_some()) {
        out.push(problem(
            place,
            "cat_theme и cat_price работают только с type: cat",
        ));
    }
    for file in q.files() {
        if !is_local(file) {
            out.push(problem(
                place,
                format!("путь «{file}» должен вести внутрь папки пака"),
            ));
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
