use std::collections::HashSet;
use std::fmt;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use crate::Rules;

/// Версия формата, которую понимает эта сборка.
const FORMAT: u32 = 1;

/// Пак вопросов. Описание формата: `docs/pack-format.md`.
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
    /// Темы для перестрелки при равном счёте лидеров, по одной на перестрелку.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiebreak: Vec<Theme>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Round {
    pub name: String,
    /// Цены вопросов по порядку. Если не заданы: 100, 200, 300… в первом раунде,
    /// 200, 400, 600… во втором и так далее.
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
    /// В финальной теме ровно один вопрос.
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
    /// Другие ответы, которые можно засчитать.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accept: Vec<String>,
    /// Пояснение к ответу, его видят все.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Что показать вместе с ответом.
    #[serde(skip_serializing_if = "Media::is_empty")]
    pub answer_media: Media,
    /// Подсказка, которую видит только ведущий.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_note: Option<String>,
    /// Своя цена вместо цены из `prices`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<i64>,
    #[serde(rename = "type")]
    pub kind: QuestionType,
    /// Тема кота в мешке, если она отличается от темы на табло.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cat_theme: Option<String>,
    /// Цена кота в мешке. Без неё игрок выбирает наименьшую или наибольшую в раунде.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cat_price: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionType {
    #[default]
    Normal,
    /// Кот в мешке.
    Cat,
    Auction,
}

/// Пути к файлам относительно папки пака.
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

/// Ошибка в содержании пака: где она и что не так.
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
    /// Неверный YAML, лишнее или пропущенное поле; текст содержит строку и столбец.
    #[error("ошибка в разметке пака: {0}")]
    Syntax(String),
    #[error("в паке есть ошибки:\n{}", .0.iter().map(|p| format!("  {p}")).collect::<Vec<_>>().join("\n"))]
    Invalid(Vec<Problem>),
}

impl Pack {
    /// Разбирает и проверяет пак. Наличие файлов медиа здесь не проверяется.
    pub fn from_yaml(source: &str) -> Result<Self, PackError> {
        let pack = Self::parse(source)?;
        into_result(pack.problems())?;
        Ok(pack)
    }

    /// Загружает пак из файла или из папки с `pack.yaml` и проверяет,
    /// что все файлы медиа лежат рядом с ним.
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

    /// Все ошибки в содержании пака, а не только первая.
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
    /// Цена вопроса с учётом `prices`, собственной цены и номера раунда (с нуля).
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

/// Пак могут прислать чужие люди, поэтому медиа не должно выходить из его папки.
fn is_local(file: &str) -> bool {
    !file.is_empty()
        && !file.contains(['\\', ':'])
        && Path::new(file)
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}
