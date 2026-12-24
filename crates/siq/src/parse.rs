//! Parses `content.xml` of versions 3, 4 and 5.

use std::collections::HashMap;
use std::time::Duration;

use roxmltree::{Document, Node, ParsingOptions};

use crate::archive::SiqError;
use crate::model::*;
use crate::warning::{Place, Warnings};

const MAX_VERSION: f64 = 5.0;
const EMPTY_CELL_PRICE: i64 = -1;
const MAX_XML_NODES: u32 = 2_000_000;

type Element<'a, 'i> = Node<'a, 'i>;

pub(crate) fn parse_package(
    content: &str,
    legacy_directories: &[String],
    warnings: &mut Warnings,
) -> Result<Package, SiqError> {
    let document = parse_xml(content)?;
    let root = document.root_element();
    if name(root) != "package" {
        return Err(SiqError::BadXml("нет элемента package".to_owned()));
    }

    let version = attribute(root, "version")
        .trim()
        .parse::<f64>()
        .unwrap_or(MAX_VERSION);
    if version > MAX_VERSION {
        return Err(SiqError::UnsupportedVersion(version));
    }

    let mut links = Links::default();
    if let Some(global) = child(root, "global") {
        links.read(global);
    }
    for xml in legacy_directories {
        match parse_xml(xml) {
            Ok(document) => links.read(document.root()),
            Err(_) => warnings.add("справочник авторов и источников повреждён, он пропущен"),
        }
    }

    let mut reader = Reader {
        version,
        links,
        warnings,
    };
    let info = reader.info(root);
    let logo = attribute(root, "logo");
    let logo = match logo.strip_prefix('@') {
        _ if logo.is_empty() => None,
        Some(file) => Some(MediaSource::Archive(file.to_owned())),
        None => Some(MediaSource::External(logo.to_owned())),
    };
    let rounds = nested(root, "rounds", "round")
        .enumerate()
        .map(|(index, node)| reader.round(index, node))
        .collect();

    Ok(Package {
        name: attribute(root, "name").to_owned(),
        version,
        date: attribute(root, "date").to_owned(),
        publisher: attribute(root, "publisher").to_owned(),
        contact_uri: attribute(root, "contactUri").to_owned(),
        restriction: attribute(root, "restriction").to_owned(),
        language: attribute(root, "language").to_owned(),
        difficulty: attribute(root, "difficulty").parse().ok(),
        logo,
        tags: nested(root, "tags", "tag")
            .map(text)
            .filter(|tag| !tag.is_empty())
            .collect(),
        info,
        rounds,
    })
}

struct Reader<'w> {
    version: f64,
    links: Links,
    warnings: &'w mut Warnings,
}

impl Reader<'_> {
    fn info(&self, owner: Element) -> Info {
        let Some(info) = child(owner, "info") else {
            return Info::default();
        };
        let comment = |tag| child(info, tag).map(text).unwrap_or_default();
        Info {
            authors: nested(info, "authors", "author")
                .map(|node| self.links.author(text(node)))
                .filter(|author| !author.is_empty())
                .collect(),
            sources: nested(info, "sources", "source")
                .map(|node| self.links.source(text(node)))
                .filter(|source| !source.is_empty())
                .collect(),
            comments: comment("comments"),
            showman_comments: comment("showmanComments"),
        }
    }

    fn round(&mut self, index: usize, node: Element) -> Round {
        let round_name = attribute(node, "name").to_owned();
        let shown_name = if round_name.is_empty() {
            format!("Раунд {}", index + 1)
        } else {
            round_name.clone()
        };
        self.warnings.place = Place {
            round: Some(shown_name),
            ..Place::default()
        };

        let kind = match attribute(node, "type") {
            "" | "standart" | "table" => RoundKind::Table,
            "final" | "themeList" => RoundKind::Final,
            other => RoundKind::Unknown(other.to_owned()),
        };
        let info = self.info(node);
        let themes = nested(node, "themes", "theme")
            .map(|node| self.theme(node))
            .collect();
        self.warnings.place = Place::default();
        Round {
            name: round_name,
            kind,
            info,
            themes,
        }
    }

    fn theme(&mut self, node: Element) -> Theme {
        let name = attribute(node, "name").to_owned();
        self.warnings.place.theme = Some(name.clone());
        let info = self.info(node);
        let questions = nested(node, "questions", "question")
            .map(|node| self.question(node))
            .collect();
        self.warnings.place.price = None;
        self.warnings.place.theme = None;
        Theme {
            name,
            info,
            questions,
        }
    }

    fn question(&mut self, node: Element) -> Option<Question> {
        let price = attribute(node, "price").trim();
        let price = price.parse::<i32>().map(i64::from).unwrap_or_else(|_| {
            self.warnings.place.price = None;
            self.warnings.add(format!(
                "не удалось прочитать цену вопроса «{price}», взят 0"
            ));
            0
        });
        if price == EMPTY_CELL_PRICE {
            return None;
        }
        self.warnings.place.price = Some(price);

        let answers = |tag| {
            nested(node, tag, "answer")
                .map(text)
                .filter(|answer| !answer.trim().is_empty())
                .collect()
        };
        let mut question = Question {
            price,
            kind: QuestionKind::Default,
            info: self.info(node),
            body: Vec::new(),
            answer_content: Vec::new(),
            answer_type: AnswerType::Text,
            right: answers("right"),
            wrong: answers("wrong"),
            answer_duration: None,
        };

        // Some packs declare the new version but still store questions the old way.
        let is_legacy = self.version < MAX_VERSION
            || (child(node, "params").is_none() && child(node, "scenario").is_some());
        if is_legacy {
            self.legacy_question(node, &mut question);
        } else {
            self.modern_question(node, &mut question);
        }
        Some(question)
    }

    /// Question of versions 3 and 4: `<type>` with parameters and a `<scenario>` of atoms.
    fn legacy_question(&mut self, node: Element, question: &mut Question) {
        let kind_node = child(node, "type");
        let kind = kind_node
            .map(|node| attribute(node, "name"))
            .unwrap_or_default();
        let param = |wanted: &str| {
            children(kind_node?, "param")
                .find(|node| attribute(*node, "name") == wanted)
                .map(text)
        };

        question.kind = match kind {
            "" | "simple" => QuestionKind::Default,
            "auction" => QuestionKind::Stake,
            "sponsored" => QuestionKind::NoRisk,
            "cat" | "bagcat" => {
                let is_bag = kind == "bagcat";
                QuestionKind::Secret(Secret {
                    theme: param("theme").unwrap_or_default(),
                    price: self.legacy_price(&param("cost").unwrap_or_default()),
                    can_give_self: is_bag && param("self").as_deref() == Some("true"),
                    reveal: match param("knows").as_deref() {
                        Some("before") if is_bag => SecretReveal::BeforeGiving,
                        Some("never") if is_bag => SecretReveal::NoQuestion,
                        _ => SecretReveal::AfterGiving,
                    },
                })
            }
            other => modern_kind(other).unwrap_or_else(|| QuestionKind::Custom(other.to_owned())),
        };

        let mut after_marker = false;
        for atom in nested(node, "scenario", "atom") {
            let kind = attribute(atom, "type");
            if kind == "marker" {
                after_marker = true;
                continue;
            }
            let item = legacy_item(kind, attribute(atom, "time"), text(atom));
            if after_marker {
                question.answer_content.push(item);
            } else {
                question.body.push(item);
            }
        }
    }

    /// Secret question price in the old notation: `500`, `[100;500]` or `[100;500]/200`.
    fn legacy_price(&mut self, value: &str) -> SecretPrice {
        let value = value.trim();
        let range = || {
            let (range, step) = value.strip_prefix('[')?.split_once(']')?;
            let (min, max) = range.split_once(';')?;
            let step = step
                .strip_prefix('/')
                .and_then(|step| step.trim().parse::<i32>().ok());
            Some((
                min.trim().parse::<i32>().ok()?,
                max.trim().parse::<i32>().ok()?,
                step.unwrap_or(0),
            ))
        };
        if let Ok(price) = value.parse::<i32>() {
            secret_price(price, price, 0)
        } else if let Some((min, max, step)) = range() {
            secret_price(min, max, step)
        } else {
            self.warnings.add(format!(
                "не удалось прочитать цену кота «{value}», будет выбор из крайних цен раунда"
            ));
            SecretPrice::RoundMinOrMax
        }
    }

    /// Question of version 5: the type is an attribute, the rest is in `<params>`.
    fn modern_question(&mut self, node: Element, question: &mut Question) {
        let mut params = HashMap::new();
        for param in nested(node, "params", "param") {
            params.insert(attribute(param, "name"), param);
        }
        let simple = |name: &str| params.get(name).map(|node| text(*node));
        let content = |name: &str| {
            params
                .get(name)
                .map(|node| items(*node))
                .unwrap_or_default()
        };

        let kind = attribute(node, "type");
        question.kind = match kind {
            "secret" | "secretPublicPrice" | "secretNoQuestion" => {
                let number =
                    |set: Element, name| attribute(set, name).trim().parse::<i32>().unwrap_or(0);
                let price = params
                    .get("price")
                    .and_then(|node| child(*node, "numberSet"))
                    .map(|set| {
                        secret_price(
                            number(set, "minimum"),
                            number(set, "maximum"),
                            number(set, "step"),
                        )
                    });
                if price.is_none() {
                    self.warnings
                        .add("у кота не указана цена, будет выбор из крайних цен раунда");
                }
                QuestionKind::Secret(Secret {
                    theme: simple("theme").unwrap_or_default(),
                    price: price.unwrap_or(SecretPrice::RoundMinOrMax),
                    can_give_self: simple("selectionMode").as_deref() == Some("any"),
                    reveal: match kind {
                        "secretPublicPrice" => SecretReveal::BeforeGiving,
                        "secretNoQuestion" => SecretReveal::NoQuestion,
                        _ => SecretReveal::AfterGiving,
                    },
                })
            }
            other => modern_kind(other).unwrap_or_else(|| QuestionKind::Custom(other.to_owned())),
        };

        question.body = content("question");
        question.answer_content = content("answer");
        question.answer_duration = simple("answerDuration")
            .and_then(|seconds| seconds.trim().parse().ok())
            .filter(|seconds| *seconds > 0)
            .map(Duration::from_secs);

        let deviation = || {
            let value =
                simple("answerDeviation").and_then(|value| value.trim().parse::<f64>().ok());
            value
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or(0.0)
        };
        question.answer_type = match simple("answerType").unwrap_or_default().trim() {
            "" | "text" => AnswerType::Text,
            "number" => AnswerType::Number {
                deviation: deviation(),
            },
            "point" => AnswerType::Point {
                deviation: deviation(),
            },
            "client" => AnswerType::Client,
            "select" => {
                let options: Vec<_> = params
                    .get("answerOptions")
                    .into_iter()
                    .flat_map(|group| children(*group, "param"))
                    .filter_map(|option| {
                        // SIGame also uses only the first item of an option.
                        let content = items(option).into_iter().next()?;
                        Some(AnswerOption {
                            label: attribute(option, "name").to_owned(),
                            content,
                        })
                    })
                    .collect();
                if options.len() < 2 {
                    self.warnings
                        .add("вариантов ответа меньше двух, вопрос станет обычным, без вариантов");
                    AnswerType::Text
                } else {
                    AnswerType::Select(options)
                }
            }
            other => AnswerType::Unknown(other.to_owned()),
        };

        if let Some(script) = child(node, "script") {
            self.warnings.add(
                "у вопроса собственный сценарий; перенесены только содержимое и ответ, \
                 особые правила розыгрыша нет",
            );
            let mut asked = false;
            for step in children(script, "step") {
                match attribute(step, "type") {
                    "askAnswer" => asked = true,
                    "showContent" => {
                        let Some(param) = children(step, "param")
                            .find(|param| attribute(*param, "name") == "content")
                        else {
                            continue;
                        };
                        // A reference points at question parameters, which are already read above.
                        if is_true(attribute(param, "isRef")) {
                            continue;
                        }
                        let target = if asked {
                            &mut question.answer_content
                        } else {
                            &mut question.body
                        };
                        target.extend(items(param));
                    }
                    _ => {}
                }
            }
        }

        const KNOWN: [&str; 11] = [
            "question",
            "answer",
            "answerType",
            "answerOptions",
            "answerDeviation",
            "theme",
            "price",
            "selectionMode",
            "answerDuration",
            "completionMode",
            "",
        ];
        let mut unknown: Vec<_> = params.keys().filter(|name| !KNOWN.contains(name)).collect();
        unknown.sort_unstable();
        for name in unknown {
            self.warnings
                .add(format!("неизвестный параметр вопроса «{name}» пропущен"));
        }
        if simple("completionMode").as_deref() == Some("firstCorrect") {
            self.warnings.add(
                "в SIGame вопрос для всех заканчивается на первом верном ответе, это не перенесено",
            );
        }
    }
}

fn modern_kind(name: &str) -> Option<QuestionKind> {
    Some(match name {
        "" | "simple" | "withButton" => QuestionKind::Default,
        "stake" => QuestionKind::Stake,
        "stakeAll" => QuestionKind::StakeAll,
        "noRisk" | "forYourself" => QuestionKind::NoRisk,
        "forAll" => QuestionKind::ForAll,
        _ => return None,
    })
}

/// Applies the same corrections as `QuestionEngine.PreprocessRange`.
fn secret_price(min: i32, max: i32, step: i32) -> SecretPrice {
    let (mut min, max, mut step) = (i64::from(min), i64::from(max), i64::from(step));
    if max < 0 {
        return SecretPrice::RoundMinOrMax;
    }
    if min < 0 {
        (min, step) = (0, 0);
    }
    if min == 0 && max == 0 {
        return SecretPrice::RoundMinOrMax;
    }
    if max <= min {
        return SecretPrice::Fixed(min);
    }
    // Zero step means that only the two extreme prices are available.
    if step <= 0 || step > max - min {
        step = max - min;
    }
    SecretPrice::Range { min, max, step }
}

fn legacy_item(kind: &str, time: &str, value: String) -> ContentItem {
    // The schema allows fractional time; -1 means "show together with the next atom".
    let time = time.trim().parse::<f64>().unwrap_or(0.0);
    let content = match (kind, value.strip_prefix('@')) {
        ("" | "text" | "say", _) => Content::Text(value),
        (_, Some(file)) => media(legacy_kind(kind), MediaSource::Archive(file.to_owned())),
        (_, None) => media(legacy_kind(kind), MediaSource::External(value)),
    };
    ContentItem {
        content,
        placement: match kind {
            "say" => Placement::Replic,
            "voice" | "audio" => Placement::Background,
            _ => Placement::Screen,
        },
        duration: seconds(time),
        wait_for_finish: time != -1.0,
    }
}

fn legacy_kind(kind: &str) -> &str {
    if kind == "voice" { "audio" } else { kind }
}

fn items(param: Element) -> Vec<ContentItem> {
    if attribute(param, "type") != "content" {
        // Content without markup: SIGame reads it as a simple parameter.
        let value = text(param);
        return if value.trim().is_empty() {
            Vec::new()
        } else {
            vec![plain_text(value)]
        };
    }
    children(param, "item").map(item).collect()
}

fn plain_text(value: String) -> ContentItem {
    ContentItem {
        content: Content::Text(value),
        placement: Placement::Screen,
        duration: None,
        wait_for_finish: true,
    }
}

fn item(node: Element) -> ContentItem {
    let kind = attribute(node, "type");
    let value = text(node);
    let content = match kind {
        "" | "text" => Content::Text(value),
        _ if is_true(attribute(node, "isRef")) => media(kind, MediaSource::Archive(value)),
        _ => media(kind, MediaSource::External(value)),
    };
    ContentItem {
        content,
        placement: match attribute(node, "placement") {
            "" if kind == "audio" => Placement::Background,
            "" | "screen" => Placement::Screen,
            "replic" => Placement::Replic,
            "background" => Placement::Background,
            other => Placement::Unknown(other.to_owned()),
        },
        duration: time_span(attribute(node, "duration")),
        wait_for_finish: !attribute(node, "waitForFinish")
            .trim()
            .eq_ignore_ascii_case("false"),
    }
}

fn media(kind: &str, source: MediaSource) -> Content {
    let kind = match kind {
        "image" => MediaKind::Image,
        "audio" => MediaKind::Audio,
        "video" => MediaKind::Video,
        "html" => MediaKind::Html,
        other => {
            let (MediaSource::Archive(value) | MediaSource::External(value)) = source;
            return Content::Unknown {
                kind: other.to_owned(),
                value,
            };
        }
    };
    Content::Media { kind, source }
}

/// `hh:mm:ss`, seconds may be fractional.
fn time_span(value: &str) -> Option<Duration> {
    let mut parts = value.trim().split(':');
    let hours = parts.next()?.parse::<u32>().ok()?;
    let minutes = parts.next()?.parse::<u32>().ok()?;
    let secs = parts.next()?.parse::<f64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    seconds(f64::from(hours) * 3600.0 + f64::from(minutes) * 60.0 + secs)
}

fn seconds(value: f64) -> Option<Duration> {
    if value > 0.0 {
        Duration::try_from_secs_f64(value).ok()
    } else {
        None
    }
}

fn is_true(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("true")
}

/// Directory that authors and sources refer to as `@id` or `@id#details`.
#[derive(Default)]
struct Links {
    authors: HashMap<String, String>,
    sources: HashMap<String, String>,
}

impl Links {
    fn read(&mut self, parent: Element) {
        let field = |node, tag| child(node, tag).map(text).unwrap_or_default();
        let id = |node| attribute(node, "id").to_owned();

        for node in nested(parent, "Authors", "Author") {
            let names = [
                field(node, "Name"),
                field(node, "SecondName"),
                field(node, "Surname"),
            ];
            self.authors.insert(id(node), join(&names, " "));
        }
        for node in nested(parent, "Sources", "Source") {
            let author = field(node, "Author").trim_end_matches('.').to_owned();
            let title = join(&[author, field(node, "Title")], ". ");
            let year = field(node, "Year");
            let year = if year == "0" { String::new() } else { year };
            let parts = [title, field(node, "City"), field(node, "Publish"), year];
            self.sources.insert(id(node), join(&parts, ", "));
        }
    }

    fn author(&self, value: String) -> String {
        resolve(&self.authors, value)
    }

    fn source(&self, value: String) -> String {
        resolve(&self.sources, value)
    }
}

fn resolve(directory: &HashMap<String, String>, value: String) -> String {
    let Some(link) = value.strip_prefix('@') else {
        return value;
    };
    let (id, tail) = link.split_once('#').unwrap_or((link, ""));
    match directory.get(id) {
        Some(found) => format!("{found}{tail}"),
        None => value,
    }
}

fn join(parts: &[String], separator: &str) -> String {
    let parts: Vec<_> = parts
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect();
    parts.join(separator)
}

fn parse_xml(xml: &str) -> Result<Document<'_>, SiqError> {
    // DTD is forbidden, which rules out entity expansion bombs and external entities.
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        ..Default::default()
    };
    Document::parse_with_options(xml, options).map_err(|error| SiqError::BadXml(error.to_string()))
}

// Names are compared without the namespace: it changed from version to version.

fn name<'a>(node: Element<'a, '_>) -> &'a str {
    node.tag_name().name()
}

fn attribute<'a>(node: Element<'a, '_>, name: &str) -> &'a str {
    node.attribute(name).unwrap_or_default()
}

fn children<'a, 'i>(
    node: Element<'a, 'i>,
    tag: &'static str,
) -> impl Iterator<Item = Element<'a, 'i>> {
    node.children()
        .filter(move |child| child.is_element() && name(*child) == tag)
}

fn child<'a, 'i>(node: Element<'a, 'i>, tag: &'static str) -> Option<Element<'a, 'i>> {
    children(node, tag).next()
}

fn nested<'a, 'i>(
    node: Element<'a, 'i>,
    list: &'static str,
    tag: &'static str,
) -> impl Iterator<Item = Element<'a, 'i>> {
    children(node, list).flat_map(move |list| children(list, tag))
}

fn text(node: Element) -> String {
    node.children()
        .filter_map(|child| child.is_text().then(|| child.text()).flatten())
        .collect()
}
