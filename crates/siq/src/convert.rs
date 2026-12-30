//! Converts a SIGame pack into the application's format.
//!
//! There is one rule: whatever our format lacks goes either into the host's notes
//! or into a warning. Nothing disappears silently.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use svoyak_core as core;
use svoyak_core::QuestionType;

use crate::ImportError;
use crate::archive::{MediaError, SiqArchive};
use crate::model::*;
use crate::warning::{Place, Warnings};

/// Media folder inside the pack folder.
const MEDIA_DIR: &str = "media";

pub(crate) fn convert<R: Read + Seek>(
    archive: &mut SiqArchive<R>,
    package: Package,
    dir: &Path,
    warnings: &mut Warnings,
) -> Result<core::Pack, ImportError> {
    let mut converter = Converter {
        archive,
        dir,
        warnings,
        files: HashMap::new(),
        simplified: 0,
        inherited: Vec::new(),
    };
    converter.package(package)
}

struct Converter<'a, R> {
    archive: &'a mut SiqArchive<R>,
    dir: &'a Path,
    warnings: &'a mut Warnings,
    /// Files already unpacked: several questions often refer to the same one.
    files: HashMap<(MediaKind, usize), String>,
    /// Number of questions whose parts were shown in sequence or for a set time.
    simplified: usize,
    /// Round and theme info, which questions inherit in SIGame.
    inherited: Vec<Info>,
}

/// Question or answer content laid out into the fields of our format.
#[derive(Default)]
struct Parts {
    text: Vec<String>,
    media: core::Media,
    /// What cannot be shown but is worth telling the host.
    notes: Vec<String>,
}

impl<R: Read + Seek> Converter<'_, R> {
    fn package(&mut self, package: Package) -> Result<core::Pack, ImportError> {
        if package.logo.is_some() {
            self.warnings.add("логотип пака не перенесён");
        }
        if !package.info.showman_comments.trim().is_empty() {
            self.lost_comment(
                "комментарий пака для ведущего",
                &package.info.showman_comments,
            );
        }

        let mut rules = core::Rules::default();
        self.cat_to_self(&package, &mut rules);

        let (mut tables, mut finals): (Vec<_>, Vec<_>) = package
            .rounds
            .iter()
            .enumerate()
            .partition(|(_, round)| round.kind != RoundKind::Final);
        // We have a single final and it is always last. A pack without regular rounds is unplayable.
        let is_empty = |round: &Round| {
            round
                .themes
                .iter()
                .all(|t| t.questions.iter().all(Option::is_none))
        };
        let final_round = if tables.iter().all(|(_, round)| is_empty(round)) {
            None
        } else {
            finals.pop()
        };
        for (index, round) in &finals {
            self.enter_round(*index, round);
            self.warnings.add(if final_round.is_some() {
                "финал может быть только один, этот станет обычным раундом"
            } else {
                "в паке нет обычных раундов, поэтому финал станет обычным раундом"
            });
        }
        if let Some((index, round)) = final_round
            && index + 1 != package.rounds.len()
        {
            self.enter_round(index, round);
            self.warnings.add("финал перенесён в конец игры");
        }
        tables.append(&mut finals);
        tables.sort_by_key(|(index, _)| *index);

        let mut rounds = Vec::new();
        for (index, round) in tables {
            if let Some(round) = self.table(index, rounds.len(), round)? {
                rounds.push(round);
            }
        }
        let final_round = match final_round {
            Some((index, round)) => self.final_round(index, round)?,
            None => None,
        };
        self.warnings.place = Place::default();
        if rounds.is_empty() {
            return Err(ImportError::NoQuestions);
        }
        if self.simplified > 0 {
            self.warnings.add(format!(
                "части вопроса или ответа показывались по очереди или заданное время, теперь \
                 показываются сразу (вопросов: {})",
                self.simplified
            ));
        }

        let title = package.name.trim();
        Ok(core::Pack {
            format: core::FORMAT,
            title: if title.is_empty() {
                "Пак без названия".into()
            } else {
                title.into()
            },
            author: optional(package.info.authors.join(", ")),
            description: optional(description(&package)),
            rules,
            rounds,
            final_round,
            tiebreak: Vec::new(),
        })
    }

    /// Keeping a secret question for oneself is a single rule for the whole game here.
    fn cat_to_self(&mut self, package: &Package, rules: &mut core::Rules) {
        let secrets = package
            .rounds
            .iter()
            .filter(|round| round.kind != RoundKind::Final)
            .flat_map(|round| &round.themes)
            .flat_map(|theme| theme.questions.iter().flatten())
            .filter_map(|question| match &question.kind {
                QuestionKind::Secret(secret) => Some(secret.can_give_self),
                _ => None,
            });
        let (mut allowed, mut forbidden) = (0, 0);
        for can_give_self in secrets {
            *if can_give_self {
                &mut allowed
            } else {
                &mut forbidden
            } += 1;
        }
        rules.cat_to_self = allowed > forbidden;
        if allowed > 0 && forbidden > 0 {
            self.warnings.add(format!(
                "часть котов в мешке можно было оставить себе ({allowed}), часть нет ({forbidden}); \
                 теперь правило общее: {}",
                if rules.cat_to_self { "можно" } else { "нельзя" }
            ));
        }
    }

    fn enter_round(&mut self, index: usize, round: &Round) {
        let place = Place {
            round: Some(round_name(index, round)),
            ..Place::default()
        };
        self.warnings.place = place;
    }

    fn round_info(&mut self, round: &Round) {
        if !round.info.comments.trim().is_empty() {
            self.lost_comment("комментарий раунда", &round.info.comments);
        }
        self.inherited = vec![round.info.clone()];
    }

    fn table(
        &mut self,
        index: usize,
        position: usize,
        round: &Round,
    ) -> Result<Option<core::Round>, ImportError> {
        self.enter_round(index, round);
        if let RoundKind::Unknown(kind) = &round.kind {
            self.warnings.add(format!(
                "неизвестный вид раунда «{kind}», он станет обычным"
            ));
        }
        self.round_info(round);

        // Prices of 0 and below are invalid here but do occur in SIGame packs.
        let price = |column: usize, price: i64| {
            if price > 0 {
                price
            } else {
                100 * (position as i64 + 1) * (column as i64 + 1)
            }
        };
        let is_final = round.kind == RoundKind::Final;
        let round_prices: Vec<i64> = round
            .themes
            .iter()
            .flat_map(|theme| theme.questions.iter().flatten().enumerate())
            .map(|(column, question)| price(column, question.price))
            .collect();
        let extremes = (
            round_prices.iter().copied().min().unwrap_or_default(),
            round_prices.iter().copied().max().unwrap_or_default(),
        );

        let mut themes = Vec::new();
        let mut names = HashSet::new();
        for (theme_index, theme) in round.themes.iter().enumerate() {
            let Some(name) = self.enter_theme(theme_index, theme, &mut names) else {
                continue;
            };
            let last = theme
                .questions
                .iter()
                .rposition(Option::is_some)
                .unwrap_or_default();
            let gaps = theme.questions[..last]
                .iter()
                .filter(|cell| cell.is_none())
                .count();
            if gaps > 0 {
                self.warnings.add(format!(
                    "пустые клетки табло убраны ({gaps}), вопросы после них сдвинулись"
                ));
            }

            let mut questions = Vec::new();
            for (column, question) in theme.questions.iter().flatten().enumerate() {
                let new_price = price(column, question.price);
                self.warnings.place.price = Some(new_price);
                if new_price != question.price && !is_final {
                    self.warnings.add(format!(
                        "цена {} не подходит, вместо неё {new_price}",
                        question.price
                    ));
                }
                let mut question = self.question(question, Some(extremes))?;
                question.price = Some(new_price);
                questions.push(question);
            }
            themes.push(self.leave_theme(name, theme, questions));
        }
        if themes.is_empty() {
            self.warnings.add("в раунде нет вопросов, он пропущен");
            return Ok(None);
        }
        let prices = common_prices(&mut themes);
        Ok(Some(core::Round {
            name: round_name(index, round),
            prices,
            themes,
        }))
    }

    fn final_round(
        &mut self,
        index: usize,
        round: &Round,
    ) -> Result<Option<core::Final>, ImportError> {
        self.enter_round(index, round);
        self.round_info(round);
        let mut themes = Vec::new();
        let mut names = HashSet::new();
        for (theme_index, theme) in round.themes.iter().enumerate() {
            let Some(name) = self.enter_theme(theme_index, theme, &mut names) else {
                continue;
            };
            let mut questions = theme.questions.iter().flatten();
            let Some(first) = questions.next() else {
                continue;
            };
            let extra = questions.count();
            if extra > 0 {
                self.warnings.add(format!(
                    "в финале играется только первый вопрос темы, остальные ({extra}) не перенесены"
                ));
            }
            let question = self.question(first, None)?;
            themes.push(self.leave_theme(name, theme, vec![question]));
        }
        if themes.is_empty() {
            self.warnings.add("в финале нет вопросов, он пропущен");
            return Ok(None);
        }
        Ok(Some(core::Final { themes }))
    }

    /// Theme name unique within the round, or `None` if there is nothing to play in it.
    fn enter_theme(
        &mut self,
        index: usize,
        theme: &Theme,
        names: &mut HashSet<String>,
    ) -> Option<String> {
        let trimmed = theme.name.trim();
        let base = if trimmed.is_empty() {
            format!("Тема {}", index + 1)
        } else {
            trimmed.to_owned()
        };
        self.warnings.place.theme = Some(base.clone());
        if theme.questions.iter().flatten().next().is_none() {
            self.warnings.add("в теме нет вопросов, она пропущена");
            self.warnings.place.theme = None;
            return None;
        }

        let mut name = base.clone();
        let mut number = 2;
        while !names.insert(name.to_lowercase()) {
            name = format!("{base} ({number})");
            number += 1;
        }
        if name != base {
            self.warnings.add(format!(
                "такая тема в раунде уже есть, эта названа «{name}»"
            ));
        }
        self.inherited.truncate(1);
        self.inherited.push(theme.info.clone());
        Some(name)
    }

    fn leave_theme(
        &mut self,
        name: String,
        theme: &Theme,
        questions: Vec<core::Question>,
    ) -> core::Theme {
        self.warnings.place.price = None;
        self.warnings.place.theme = None;
        core::Theme {
            name,
            comment: optional(theme.info.comments.clone()),
            questions,
        }
    }

    /// `extremes` are the lowest and highest prices of the round; a final question has none.
    fn question(
        &mut self,
        question: &Question,
        extremes: Option<(i64, i64)>,
    ) -> Result<core::Question, ImportError> {
        let mut result = core::Question::default();
        let mut notes = Vec::new();

        self.kind(question, extremes, &mut result, &mut notes);
        if let QuestionKind::Secret(Secret {
            reveal: SecretReveal::NoQuestion,
            ..
        }) = &question.kind
            && extremes.is_some()
        {
            // Accepting the answer has the same effect as in SIGame: the price without a question.
            result.text = "Этот кот без вопроса: получивший его сразу забирает очки.".to_owned();
            result.answer = "Ответ не нужен".to_owned();
            notes.push("Засчитайте ответ как верный.".to_owned());
            self.warnings
                .add("кот без вопроса: ведущему нужно просто засчитать ответ");
            result.host_note = optional(notes.join("\n"));
            return Ok(result);
        }

        let mut body = self.parts(&question.body, "вопросе")?;
        let shown = self.parts(&question.answer_content, "ответе")?;
        if is_sequential(&question.body) || is_sequential(&question.answer_content) {
            self.simplified += 1;
        }

        self.answer(question, &shown, &mut body, &mut result, &mut notes);

        result.text = body.text.join("\n");
        result.media = body.media;
        if result.text.is_empty() && result.media.is_empty() {
            result.text = "(в паке нет текста этого вопроса)".to_owned();
            self.warnings
                .add("в вопросе нечего показать, проверьте его");
        }
        result.answer_media = shown.media;
        let mut comment = shown.text;
        comment.retain(|text| *text != result.answer);
        comment.extend(optional(question.info.comments.clone()));
        result.comment = optional(comment.join("\n"));

        if question.answer_duration.is_some() {
            self.warnings
                .add("своё время на ответ не перенесено, действует общее");
        }
        notes.extend(body.notes);
        notes.extend(shown.notes);
        self.host_notes(&question.info, &mut notes);
        result.host_note = optional(notes.join("\n"));
        Ok(result)
    }

    fn kind(
        &mut self,
        question: &Question,
        extremes: Option<(i64, i64)>,
        result: &mut core::Question,
        notes: &mut Vec<String>,
    ) {
        let Some(extremes) = extremes else {
            if !matches!(
                question.kind,
                QuestionKind::Default | QuestionKind::StakeAll
            ) {
                self.warnings
                    .add("спецвопросов в финале не бывает, вопрос станет обычным");
            }
            return;
        };
        match &question.kind {
            QuestionKind::Default => {}
            QuestionKind::Stake => result.kind = QuestionType::Auction,
            QuestionKind::Secret(secret) => {
                result.kind = QuestionType::Cat;
                // Authors put a dash when the theme does not matter.
                result.cat_theme = optional(secret.theme.clone()).filter(|theme| theme != "-");
                match secret.price {
                    SecretPrice::Fixed(price) => result.cat_price = Some(price),
                    SecretPrice::RoundMinOrMax => {}
                    SecretPrice::Range { min, max, step } => {
                        if (min, max) != extremes || step != max - min {
                            self.warnings.add(format!(
                                "цена кота была на выбор от {min} до {max} с шагом {step}, теперь \
                                 {} или {}",
                                extremes.0, extremes.1
                            ));
                        }
                    }
                }
                if secret.reveal == SecretReveal::BeforeGiving {
                    self.warnings
                        .add("цена кота объявлялась до передачи, теперь она объявляется после");
                }
            }
            QuestionKind::NoRisk => {
                notes.push(
                    "В SIGame это вопрос без риска: отвечает только выбравший, верный ответ даёт \
                     двойную цену, неверный ничего не отнимает."
                        .to_owned(),
                );
                self.warnings
                    .add("вопросов без риска нет, вопрос станет обычным");
            }
            QuestionKind::StakeAll => {
                self.warnings
                    .add("вопросов со ставками для всех нет, вопрос станет обычным");
            }
            QuestionKind::ForAll => {
                self.warnings
                    .add("вопросов, где отвечают все, нет, вопрос станет обычным");
            }
            QuestionKind::Custom(name) => {
                self.warnings.add(format!(
                    "неизвестный тип вопроса «{name}», вопрос станет обычным"
                ));
            }
        }
    }

    fn answer(
        &mut self,
        question: &Question,
        shown: &Parts,
        body: &mut Parts,
        result: &mut core::Question,
        notes: &mut Vec<String>,
    ) {
        let mut right: Vec<String> = question
            .right
            .iter()
            .map(|answer| answer.trim().to_owned())
            .collect();

        match &question.answer_type {
            AnswerType::Text => {}
            AnswerType::Select(options) => {
                self.warnings
                    .add("варианты ответа записаны в текст вопроса, отвечают голосом");
                for option in options {
                    let value = match &option.content.content {
                        Content::Text(text) => text.trim().to_owned(),
                        _ => {
                            self.warnings.add(format!(
                                "вариант {} не текстовый, показать его нельзя",
                                option.label
                            ));
                            "(нет текста)".to_owned()
                        }
                    };
                    let line = format!("{}. {value}", option.label);
                    for answer in right.iter_mut().filter(|answer| **answer == option.label) {
                        answer.clone_from(&line);
                    }
                    body.text.push(line);
                }
            }
            AnswerType::Number { deviation } => {
                let exact = right.first().and_then(|answer| answer.parse::<f64>().ok());
                if let Some(exact) = exact.filter(|_| *deviation > 0.0) {
                    notes.push(format!(
                        "Засчитывайте числа от {} до {}.",
                        rounded(exact - deviation),
                        rounded(exact + deviation)
                    ));
                }
            }
            AnswerType::Point { .. } => {
                notes.push(
                    "Верный ответ это место на картинке, в паке записаны его координаты.".into(),
                );
                self.warnings.add(
                    "нужно было указать точку на картинке, так отвечать нельзя, решит ведущий",
                );
            }
            AnswerType::Client => {
                self.warnings
                    .add("ответ проверяла HTML-страница, это не перенесено");
            }
            AnswerType::Unknown(kind) => {
                self.warnings.add(format!(
                    "неизвестный вид ответа «{kind}», ответ станет обычным"
                ));
            }
        }

        let mut right = right.into_iter();
        result.answer = right.next().unwrap_or_else(|| match shown.text.first() {
            Some(text) => text.clone(),
            None => {
                self.warnings.add("в паке не указан ответ");
                "Ответ не указан".to_owned()
            }
        });
        result.accept = right.collect();
        if !question.wrong.is_empty() {
            notes.push(format!("Не засчитывать: {}.", question.wrong.join("; ")));
        }
    }

    /// Collects host notes, including those from the theme and the round.
    fn host_notes(&self, info: &Info, notes: &mut Vec<String>) {
        let levels = || self.inherited.iter().chain([info]);
        for level in levels() {
            notes.extend(optional(level.showman_comments.clone()));
        }
        // Authors and sources come from the nearest level that has them.
        let nearest = |list: fn(&Info) -> &Vec<String>| {
            levels()
                .map(list)
                .rfind(|list| !list.is_empty())
                .map(|list| list.join("; "))
        };
        notes.extend(nearest(|info| &info.authors).map(|authors| format!("Автор: {authors}")));
        notes.extend(nearest(|info| &info.sources).map(|sources| format!("Источник: {sources}")));
    }

    fn parts(&mut self, items: &[ContentItem], place: &str) -> Result<Parts, ImportError> {
        let mut parts = Parts::default();
        for item in items {
            match &item.content {
                Content::Text(text) => parts.text.extend(optional(text.clone())),
                Content::Unknown { kind, value } => {
                    parts
                        .notes
                        .push(format!("В {place} было содержимое «{kind}»: {value}"));
                    self.warnings.add(format!(
                        "в {place} содержимое неизвестного вида «{kind}», оно не показывается"
                    ));
                }
                Content::Media {
                    source: MediaSource::External(link),
                    ..
                } => {
                    parts.notes.push(format!("В {place} была ссылка: {link}"));
                    self.warnings.add(format!(
                        "в {place} файл из интернета, он не скачивается: {link}"
                    ));
                }
                Content::Media {
                    kind,
                    source: MediaSource::Archive(name),
                } => {
                    let slot = match kind {
                        MediaKind::Image => &mut parts.media.image,
                        MediaKind::Audio => &mut parts.media.audio,
                        MediaKind::Video => &mut parts.media.video,
                        MediaKind::Html => {
                            self.warnings.add(format!(
                                "в {place} HTML-страница «{name}», такие не поддерживаются"
                            ));
                            continue;
                        }
                    };
                    if slot.is_some() {
                        self.warnings.add(format!(
                            "в {place} несколько файлов одного вида, показывается первый, пропущен «{name}»"
                        ));
                        continue;
                    }
                    *slot = self.file(*kind, name, place)?;
                }
            }
        }
        Ok(parts)
    }

    /// Unpacks a file under a name of our own making.
    fn file(
        &mut self,
        kind: MediaKind,
        name: &str,
        place: &str,
    ) -> Result<Option<String>, ImportError> {
        let Some(entry) = self.archive.find(kind, name) else {
            self.warnings
                .add(format!("в {place} нужен файл «{name}», но в паке его нет"));
            return Ok(None);
        };
        if let Some(path) = self.files.get(&(kind, entry)) {
            return Ok(Some(path.clone()));
        }
        let Some((extension, plays)) = extension(kind, name) else {
            self.warnings.add(format!(
                "в {place} файл «{name}» неподдерживаемого вида, он пропущен"
            ));
            return Ok(None);
        };

        let path = format!("{MEDIA_DIR}/{:04}.{extension}", self.files.len() + 1);
        std::fs::create_dir_all(self.dir.join(MEDIA_DIR))?;
        let full_path = self.dir.join(&path);
        let mut file = File::create(&full_path)?;
        let result = self.archive.copy_media(kind, name, &mut file);
        drop(file);
        match result {
            Ok(_) => {}
            Err(MediaError::Write(error)) => return Err(error.into()),
            Err(error) => {
                std::fs::remove_file(full_path)?;
                self.warnings
                    .add(format!("в {place} файл «{name}» пропущен: {error}"));
                return Ok(None);
            }
        }
        if !plays {
            self.warnings.add(format!(
                "в {place} файл «{name}» может не открыться на macOS"
            ));
        }
        self.files.insert((kind, entry), path.clone());
        Ok(Some(path))
    }

    fn lost_comment(&mut self, what: &str, text: &str) {
        self.warnings
            .add(format!("{what} не перенесён: «{}»", text.trim()));
    }
}

/// Extension for the new name and whether WebKit is known to play it.
fn extension(kind: MediaKind, name: &str) -> Option<(&'static str, bool)> {
    let (plays, may_fail): (&[&'static str], &[&'static str]) = match kind {
        MediaKind::Image => (
            &["jpg", "jpeg", "png", "gif", "webp", "bmp"],
            &["avif", "tif", "tiff"],
        ),
        MediaKind::Audio => (
            &["mp3", "m4a", "aac", "wav", "flac"],
            &["ogg", "opus", "oga", "wma"],
        ),
        MediaKind::Video => (
            &["mp4", "m4v", "mov"],
            &["webm", "ogv", "avi", "mkv", "wmv", "mpg", "mpeg", "flv"],
        ),
        MediaKind::Html => (&[], &[]),
    };
    let (_, extension) = name.rsplit_once('.')?;
    let find = |list: &[&'static str]| {
        list.iter()
            .copied()
            .find(|known| extension.eq_ignore_ascii_case(known))
    };
    find(plays)
        .map(|found| (found, true))
        .or_else(|| find(may_fail).map(|found| (found, false)))
}

/// Whether display order is lost: parts followed one another or had a set time.
fn is_sequential(items: &[ContentItem]) -> bool {
    let waits = items.iter().rev().skip(1).any(|item| item.wait_for_finish);
    let all_text = items
        .iter()
        .all(|item| matches!(item.content, Content::Text(_)));
    (waits && !all_text) || items.iter().any(|item| item.duration.is_some())
}

/// Moves prices into the common round list if every theme follows it.
fn common_prices(themes: &mut [core::Theme]) -> Option<Vec<i64>> {
    let row = |theme: &core::Theme| -> Option<Vec<i64>> {
        theme
            .questions
            .iter()
            .map(|question| question.price)
            .collect()
    };
    let longest = themes.iter().filter_map(row).max_by_key(Vec::len)?;
    if !themes
        .iter()
        .filter_map(row)
        .all(|prices| longest.starts_with(&prices))
    {
        return None;
    }
    for question in themes.iter_mut().flat_map(|theme| &mut theme.questions) {
        question.price = None;
    }
    Some(longest)
}

/// Hides floating point noise such as 0.30000000000000004.
fn rounded(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

fn round_name(index: usize, round: &Round) -> String {
    let name = round.name.trim();
    if name.is_empty() {
        format!("Раунд {}", index + 1)
    } else {
        name.to_owned()
    }
}

/// Our format has no separate fields for these pack details, so they go into the description.
fn description(package: &Package) -> String {
    let mut lines = Vec::new();
    lines.extend(optional(package.info.comments.clone()));
    let difficulty = package
        .difficulty
        .map(|value| format!("{value} из 10"))
        .unwrap_or_default();
    for (label, value) in [
        ("Темы", package.tags.join(", ")),
        ("Сложность", difficulty),
        ("Ограничение", package.restriction.clone()),
        ("Дата", package.date.clone()),
        ("Издатель", package.publisher.clone()),
        ("Контакты", package.contact_uri.clone()),
        ("Источники", package.info.sources.join("; ")),
    ] {
        lines.extend(optional(value).map(|value| format!("{label}: {value}")));
    }
    lines.join("\n")
}

fn optional(text: String) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}
