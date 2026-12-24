mod common;

use std::time::Duration;

use common::{open, package, read};
use svoyak_siq::*;

fn questions(version: u32, xml: &str) -> (Vec<Option<Question>>, Vec<String>) {
    let (package, warnings) = read(&package(version, xml)).unwrap();
    let questions = package.rounds[0].themes[0].questions.clone();
    (
        questions,
        warnings.iter().map(ToString::to_string).collect(),
    )
}

fn question(version: u32, xml: &str) -> Question {
    let (mut questions, warnings) = questions(version, xml);
    assert_eq!(warnings, [] as [String; 0]);
    questions.remove(0).unwrap()
}

fn text(value: &str) -> ContentItem {
    ContentItem {
        content: Content::Text(value.into()),
        placement: Placement::Screen,
        duration: None,
        wait_for_finish: true,
    }
}

fn file(kind: MediaKind, name: &str, placement: Placement) -> ContentItem {
    let source = MediaSource::Archive(name.into());
    ContentItem {
        content: Content::Media { kind, source },
        placement,
        ..text("")
    }
}

/// The same question must read the same in the old and the new notation.
#[test]
fn legacy_and_modern_questions_match() {
    let legacy = question(
        4,
        r#"<question price="300"><scenario>
            <atom type="say">Слушайте</atom>
            <atom time="-1" type="image">@a.png</atom>
            <atom type="voice">@b.mp3</atom>
            <atom time="8">Кто это?</atom>
            <atom type="marker"/>
            <atom type="video">@c.mp4</atom>
        </scenario><right><answer>Он</answer><answer>Она</answer></right>
        <wrong><answer>Они</answer></wrong></question>"#,
    );
    let modern = question(
        5,
        r#"<question price="300"><params>
            <param name="question" type="content">
                <item placement="replic">Слушайте</item>
                <item type="image" isRef="True" waitForFinish="False">a.png</item>
                <item type="audio" isRef="True" placement="background">b.mp3</item>
                <item duration="00:00:08">Кто это?</item>
            </param>
            <param name="answer" type="content"><item type="video" isRef="True">c.mp4</item></param>
        </params><right><answer>Он</answer><answer>Она</answer></right>
        <wrong><answer>Они</answer></wrong></question>"#,
    );
    assert_eq!(legacy, modern);
    assert_eq!(
        legacy.body,
        [
            ContentItem {
                placement: Placement::Replic,
                ..text("Слушайте")
            },
            ContentItem {
                wait_for_finish: false,
                ..file(MediaKind::Image, "a.png", Placement::Screen)
            },
            file(MediaKind::Audio, "b.mp3", Placement::Background),
            ContentItem {
                duration: Some(Duration::from_secs(8)),
                ..text("Кто это?")
            },
        ]
    );
    assert_eq!(
        legacy.answer_content,
        [file(MediaKind::Video, "c.mp4", Placement::Screen)]
    );
    assert_eq!((legacy.right.len(), legacy.wrong.len()), (2, 1));
}

#[test]
fn reads_question_kinds() {
    let legacy =
        |kind: &str| question(3, &format!(r#"<question price="1">{kind}</question>"#)).kind;
    let modern = |kind: &str| question(5, &format!(r#"<question price="1" type="{kind}"/>"#)).kind;

    assert_eq!(legacy(""), QuestionKind::Default);
    assert_eq!(legacy(r#"<type name="auction"/>"#), QuestionKind::Stake);
    assert_eq!(legacy(r#"<type name="sponsored"/>"#), QuestionKind::NoRisk);
    assert_eq!(
        legacy(r#"<type name="своё"/>"#),
        QuestionKind::Custom("своё".into())
    );
    assert_eq!(modern("withButton"), QuestionKind::Default);
    assert_eq!(modern("stake"), QuestionKind::Stake);
    assert_eq!(modern("stakeAll"), QuestionKind::StakeAll);
    assert_eq!(modern("forYourself"), QuestionKind::NoRisk);
    assert_eq!(modern("noRisk"), QuestionKind::NoRisk);
    assert_eq!(modern("forAll"), QuestionKind::ForAll);
}

#[test]
fn reads_secret_prices() {
    let legacy = |cost: &str| {
        let xml = format!(
            r#"<question price="1"><type name="bagcat"><param name="theme">Т</param>
            <param name="cost">{cost}</param><param name="self">true</param>
            <param name="knows">before</param></type></question>"#
        );
        let QuestionKind::Secret(secret) = question(4, &xml).kind else {
            panic!()
        };
        assert_eq!((secret.theme.as_str(), secret.can_give_self), ("Т", true));
        assert_eq!(secret.reveal, SecretReveal::BeforeGiving);
        secret.price
    };
    assert_eq!(legacy("700"), SecretPrice::Fixed(700));
    assert_eq!(legacy("0"), SecretPrice::RoundMinOrMax);
    assert_eq!(
        legacy("[100;500]"),
        SecretPrice::Range {
            min: 100,
            max: 500,
            step: 400
        }
    );
    assert_eq!(
        legacy("[100;500]/100"),
        SecretPrice::Range {
            min: 100,
            max: 500,
            step: 100
        }
    );

    let modern = question(
        5,
        r#"<question price="1" type="secretNoQuestion"><params><param name="price" type="numberSet">
        <numberSet minimum="100" maximum="500" step="0"/></param>
        <param name="selectionMode">exceptCurrent</param></params></question>"#,
    );
    let QuestionKind::Secret(secret) = modern.kind else {
        panic!()
    };
    assert_eq!(
        secret.price,
        SecretPrice::Range {
            min: 100,
            max: 500,
            step: 400
        }
    );
    assert_eq!(
        (secret.can_give_self, secret.reveal),
        (false, SecretReveal::NoQuestion)
    );

    let (_, warnings) = questions(4, r#"<question price="5"><type name="cat"/></question>"#);
    assert_eq!(warnings.len(), 1);
    assert!(
        warnings[0].starts_with("Первый, «Тема» за 5: "),
        "{}",
        warnings[0]
    );
}

#[test]
fn reads_answer_types() {
    let select = question(
        5,
        r#"<question price="1"><params><param name="answerType">select</param>
        <param name="answerOptions" type="group">
            <param name="A" type="content"><item>Да</item></param>
            <param name="B" type="content"><item type="image" isRef="True">b.png</item></param>
        </param><param name="answerDuration">15</param></params>
        <right><answer>B</answer></right></question>"#,
    );
    let option = |label: &str, content| AnswerOption {
        label: label.into(),
        content,
    };
    assert_eq!(
        select.answer_type,
        AnswerType::Select(vec![
            option("A", text("Да")),
            option("B", file(MediaKind::Image, "b.png", Placement::Screen)),
        ])
    );
    assert_eq!(select.answer_duration, Some(Duration::from_secs(15)));

    let number = question(
        5,
        r#"<question price="1"><params><param name="answerType">number</param>
        <param name="answerDeviation">5</param></params></question>"#,
    );
    assert_eq!(number.answer_type, AnswerType::Number { deviation: 5.0 });
}

#[test]
fn reads_empty_cells_and_script() {
    let (questions, warnings) = questions(
        5,
        r#"<question price="-1"/><question price="дорого"/>
        <question price="7" type="x"><script>
            <step type="showContent"><param name="content" type="content"><item>В</item></param></step>
            <step type="askAnswer"/>
            <step type="showContent"><param name="content" type="content"><item>О</item></param></step>
        </script></question>"#,
    );
    assert!(questions[0].is_none());
    assert_eq!(questions[1].as_ref().unwrap().price, 0);
    let scripted = questions[2].as_ref().unwrap();
    assert_eq!(
        (&scripted.body[..], &scripted.answer_content[..]),
        (&[text("В")][..], &[text("О")][..])
    );
    assert_eq!(warnings.len(), 2);
}

#[test]
fn reads_package_info_and_links() {
    let content = r#"<package name="Имя" version="4" logo="@l.png" difficulty="7" language="ru-RU">
        <tags><tag>Кино</tag></tags>
        <info><authors><author>@1</author><author>Пётр</author></authors>
        <sources><source>@2#, с. 5</source></sources><comments>Общий</comments>
        <showmanComments>Тайный</showmanComments></info>
        <rounds><round name="Финал" type="themeList"/><round type="странный"/></rounds></package>"#;
    let authors = r#"<Authors><Author id="1"><Name>Анна</Name><SecondName/>
        <Surname>Ким</Surname></Author></Authors>"#;
    let sources = r#"<Sources><Source id="2"><Author>А. Б.</Author><Title>Книга</Title>
        <Year>1999</Year></Source></Sources>"#;
    let mut archive = open(&[
        // SIGame itself writes a BOM.
        ("content.xml", format!("\u{feff}{content}").as_bytes()),
        ("Texts/authors.xml", authors.as_bytes()),
        ("Texts/sources.xml", sources.as_bytes()),
    ]);
    let (package, warnings) = archive.read_package().unwrap();
    assert!(warnings.is_empty());
    assert_eq!(
        (package.name.as_str(), package.difficulty),
        ("Имя", Some(7))
    );
    assert_eq!(package.logo, Some(MediaSource::Archive("l.png".into())));
    assert_eq!(package.tags, ["Кино"]);
    assert_eq!(package.info.authors, ["Анна Ким", "Пётр"]);
    assert_eq!(package.info.sources, ["А. Б. Книга, 1999, с. 5"]);
    assert_eq!(package.info.comments, "Общий");
    assert_eq!(package.info.showman_comments, "Тайный");
    assert_eq!(package.rounds[0].kind, RoundKind::Final);
    assert_eq!(
        package.rounds[1].kind,
        RoundKind::Unknown("странный".into())
    );
}

#[test]
fn reads_utf16() {
    let xml = "\u{feff}<package name=\"Имя\" version=\"5\"/>";
    let little: Vec<u8> = xml.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let big: Vec<u8> = xml.encode_utf16().flat_map(u16::to_be_bytes).collect();
    for bytes in [little, big] {
        let (package, _) = open(&[("content.xml", &bytes)]).read_package().unwrap();
        assert_eq!(package.name, "Имя");
    }
}
