mod common;

use std::fs;
use std::path::Path;

use common::zip;
use svoyak_core::{Pack, QuestionType};
use svoyak_siq::{ImportError, Imported, Limits, import, import_with_limits};
use tempfile::TempDir;

fn run(files: &[(&str, &[u8])]) -> (TempDir, Result<Imported, ImportError>) {
    let temp = TempDir::new().unwrap();
    let siq = temp.path().join("in.siq");
    fs::write(&siq, zip(files)).unwrap();
    let result = import(&siq, &temp.path().join("packs"));
    (temp, result)
}

fn import_xml(content: &str) -> (Pack, Vec<String>) {
    let (_temp, result) = run(&[("content.xml", content.as_bytes())]);
    let imported = result.unwrap();
    (
        imported.pack,
        imported.warnings.iter().map(ToString::to_string).collect(),
    )
}

fn table(questions: &str) -> (Pack, Vec<String>) {
    import_xml(&common::package(5, questions))
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

const TEXT: &str = r#"<params><param name="question" type="content"><item>В</item></param></params>
    <right><answer>О</answer></right>"#;

#[test]
fn full_pack_is_converted_without_warnings() {
    let xml = r#"<package name="Мой пак" version="5">
      <info><authors><author>Анна</author></authors><comments>Описание</comments></info>
      <rounds>
        <round name="Первый"><themes><theme name="Звери">
          <info><comments>Назовите зверя</comments><sources><source>Книга</source></sources></info>
          <questions>
            <question price="100">
              <info><comments>Он мяукает</comments><showmanComments>Не торопите</showmanComments></info>
              <params>
                <param name="question" type="content">
                  <item waitForFinish="False">Кто: "это"? # да</item>
                  <item type="image" isRef="True" waitForFinish="False">кот 1.PNG</item>
                  <item type="audio" isRef="True">мяу.mp3</item>
                </param>
                <param name="answer" type="content"><item type="image" isRef="True">кот 1.PNG</item></param>
              </params>
              <right><answer>Кот</answer><answer>Кошка</answer></right>
              <wrong><answer>Пёс</answer></wrong>
            </question>
            <question price="200" type="stake"><params><param name="question" type="content">
              <item>yes</item></param></params><right><answer>001</answer></right></question>
            <question price="300" type="secret"><params>
              <param name="theme">Птицы</param>
              <param name="price" type="numberSet"><numberSet minimum="500" maximum="500"/></param>
              <param name="selectionMode">any</param>
              <param name="question" type="content"><item>Кто?</item></param>
            </params><right><answer>Сова</answer></right></question>
          </questions></theme></themes></round>
        <round name="Финал" type="final"><themes><theme name="Ф"><questions><question price="0">
          <params><param name="question" type="content"><item>Последний</item></param></params>
          <right><answer>Да</answer></right></question></questions></theme></themes></round>
      </rounds></package>"#;
    let (_temp, result) = run(&[
        ("content.xml", xml.as_bytes()),
        ("Images/%D0%BA%D0%BE%D1%82%201.PNG", b"cat"),
        ("Audio/мяу.mp3", b"meow"),
        ("Images/unused.png", b"unused"),
    ]);
    let Imported {
        dir,
        pack,
        warnings,
    } = result.unwrap();
    assert_eq!(warnings, []);
    assert_eq!(dir.file_name().unwrap(), "Мой пак");
    assert_eq!(pack, Pack::load(&dir).unwrap());

    assert_eq!(
        (pack.title.as_str(), pack.author.as_deref()),
        ("Мой пак", Some("Анна"))
    );
    assert_eq!(pack.description.as_deref(), Some("Описание"));
    assert!(pack.rules.cat_to_self);
    assert_eq!(pack.rounds[0].prices.as_deref(), Some(&[100, 200, 300][..]));
    let theme = &pack.rounds[0].themes[0];
    assert_eq!(theme.comment.as_deref(), Some("Назовите зверя"));

    let [cat, stake, secret] = &theme.questions[..] else {
        panic!()
    };
    assert_eq!(cat.text, "Кто: \"это\"? # да");
    assert_eq!(
        (cat.answer.as_str(), &cat.accept[..]),
        ("Кот", &["Кошка".to_owned()][..])
    );
    assert_eq!(cat.comment.as_deref(), Some("Он мяукает"));
    assert_eq!(
        cat.host_note.as_deref(),
        Some("Не засчитывать: Пёс.\nНе торопите\nИсточник: Книга")
    );
    assert_eq!(cat.media.image, cat.answer_media.image);
    let read = |file: &Option<String>| fs::read(dir.join(file.as_ref().unwrap())).unwrap();
    assert_eq!(
        (read(&cat.media.image), read(&cat.media.audio)),
        (b"cat".into(), b"meow".into())
    );
    assert_eq!(names(&dir.join("media")), ["0001.png", "0002.mp3"]);

    assert_eq!(
        (stake.kind, stake.text.as_str()),
        (QuestionType::Auction, "yes")
    );
    assert_eq!(stake.answer, "001");
    assert_eq!(
        (secret.kind, secret.cat_price),
        (QuestionType::Cat, Some(500))
    );
    assert_eq!(secret.cat_theme.as_deref(), Some("Птицы"));
    assert_eq!(
        pack.final_round.unwrap().themes[0].questions[0].text,
        "Последний"
    );
}

#[test]
fn every_loss_is_reported() {
    let warned = |question: &str, expected: &str| {
        let (pack, warnings) = table(question);
        assert!(
            warnings.iter().any(|warning| warning.contains(expected)),
            "no «{expected}» in {warnings:#?}"
        );
        pack.rounds[0].themes[0].questions[0].clone()
    };
    let kind = |kind: &str| format!(r#"<question price="100" type="{kind}">{TEXT}</question>"#);
    let params = |params: &str| {
        format!(
            r#"<question price="100"><params><param name="question" type="content"><item>В</item>
            </param>{params}</params><right><answer>B</answer></right></question>"#
        )
    };
    let items = |items: &str| {
        format!(
            r#"<question price="100"><params><param name="question" type="content">{items}</param>
            </params><right><answer>О</answer></right></question>"#
        )
    };

    for name in ["noRisk", "stakeAll", "forAll", "нечто"] {
        assert_eq!(
            warned(&kind(name), "станет обычным").kind,
            QuestionType::Normal
        );
    }
    let secret = warned(&kind("secretNoQuestion"), "кот без вопроса");
    assert_eq!(secret.kind, QuestionType::Cat);
    assert!(secret.host_note.unwrap().contains("Засчитайте"));

    let select = params(
        r#"<param name="answerType">select</param><param name="answerOptions" type="group">
        <param name="A" type="content"><item>Да</item></param>
        <param name="B" type="content"><item>Нет</item></param></param>"#,
    );
    let select = warned(&select, "варианты ответа");
    assert_eq!(
        (select.text.as_str(), select.answer.as_str()),
        ("В\nA. Да\nB. Нет", "B. Нет")
    );

    warned(
        &params(r#"<param name="answerType">point</param>"#),
        "точку на картинке",
    );
    warned(
        &params(r#"<param name="answerDuration">15</param>"#),
        "время на ответ",
    );
    warned(
        &items(r#"<item type="image" isRef="True">нет.png</item>"#),
        "в паке его нет",
    );
    warned(
        &items(r#"<item type="html" isRef="True">a.html</item>"#),
        "HTML-страница",
    );
    warned(
        &items(r#"<item duration="00:00:05">Т</item>"#),
        "сразу (вопросов: 1)",
    );
    warned(
        &format!(r#"<question price="0">{TEXT}</question>"#),
        "цена 0 не подходит",
    );
    warned(r#"<question price="100"/>"#, "не указан ответ");

    let link = warned(
        &items(r#"<item type="image">https://example.com/a.png</item>"#),
        "не скачивается",
    );
    assert!(link.media.is_empty());
    assert!(
        link.host_note
            .unwrap()
            .contains("https://example.com/a.png")
    );
}

#[test]
fn reports_files_that_do_not_fit() {
    let xml = common::package(
        5,
        r#"<question price="100"><params><param name="question" type="content">
        <item type="image" isRef="True">a.png</item><item type="image" isRef="True">b.png</item>
        <item type="video" isRef="True">evil.sh</item></param></params></question>"#,
    );
    let (_temp, result) = run(&[
        ("content.xml", xml.as_bytes()),
        ("Images/a.png", b"a"),
        ("Images/b.png", b"b"),
        ("Video/evil.sh", b"rm"),
    ]);
    let imported = result.unwrap();
    let text = format!("{:?}", imported.warnings);
    assert!(
        text.contains("пропущен «b.png»") && text.contains("«evil.sh» неподдерживаемого"),
        "{text}"
    );
    assert_eq!(names(&imported.dir.join("media")), ["0001.png"]);
}

#[test]
fn irregular_themes_keep_their_prices() {
    let xml = format!(
        r#"<package name="П" version="5"><rounds><round name="1"><themes>
        <theme name="А"><questions><question price="100">{TEXT}</question><question price="-1"/>
            <question price="300">{TEXT}</question><question price="-1"/></questions></theme>
        <theme name="а"><questions><question price="200">{TEXT}</question></questions></theme>
        <theme name="Пустая"/></themes></round></rounds></package>"#
    );
    let (pack, warnings) = import_xml(&xml);
    let round = &pack.rounds[0];
    assert_eq!(round.prices, None);
    assert_eq!(
        [
            round.price(0, 0, 0),
            round.price(0, 0, 1),
            round.price(0, 1, 0)
        ],
        [100, 300, 200]
    );
    assert_eq!(round.themes[1].name, "а (2)");
    assert_eq!(warnings.len(), 3, "{warnings:#?}");
    assert!(warnings[0].starts_with("Раунд 1, «А»: пустые клетки табло убраны (1)"));
}

#[test]
fn finals_are_moved_to_the_end() {
    let round = |name: &str, kind: &str| {
        format!(
            r#"<round name="{name}" type="{kind}"><themes><theme name="Т"><questions>
            <question price="0">{TEXT}</question></questions></theme></themes></round>"#
        )
    };
    let package = |rounds: &str| {
        format!(r#"<package name="П" version="5"><rounds>{rounds}</rounds></package>"#)
    };

    let rounds = [
        round("Ф1", "final"),
        round("Ф2", "final"),
        round("О", "standart"),
    ]
    .concat();
    let (pack, warnings) = import_xml(&package(&rounds));
    let order: Vec<_> = pack
        .rounds
        .iter()
        .map(|round| round.name.as_str())
        .collect();
    assert_eq!(order, ["Ф1", "О"]);
    assert!(pack.final_round.is_some());
    assert!(
        warnings
            .iter()
            .any(|warning| warning.starts_with("Ф2: финал перенесён"))
    );

    let empty = r#"<round name="Пустой"/>"#;
    let (pack, _) = import_xml(&package(&format!("{empty}{}", round("Ф", "final"))));
    assert_eq!((pack.rounds.len(), pack.final_round), (1, None));
}

#[test]
fn hostile_names_stay_inside_the_packs_folder() {
    let xml = r#"<package name="../../etc/пак" version="5"><rounds><round name="1"><themes>
        <theme name="Т"><questions><question price="1"><params>
        <param name="question" type="content"><item type="image" isRef="True">../../evil.png</item></param>
        <param name="answer" type="content"><item type="image" isRef="True">evil.png</item></param>
        </params></question></questions></theme></themes></round></rounds></package>"#;
    let (temp, result) = run(&[
        ("content.xml", xml.as_bytes()),
        ("Images/../../evil.png", b"evil"),
        ("../outside.png", b"evil"),
    ]);
    let imported = result.unwrap();
    assert_eq!(imported.dir, temp.path().join("packs/etc пак"));
    assert_eq!(names(temp.path()), ["in.siq", "packs"]);
    assert_eq!(names(&imported.dir), ["media", "pack.yaml"]);
    assert_eq!(names(&imported.dir.join("media")), ["0001.png"]);
}

#[test]
fn repeated_import_makes_a_new_folder_and_failure_leaves_none() {
    let temp = TempDir::new().unwrap();
    let packs = temp.path().join("packs");
    let siq = temp.path().join("in.siq");
    let good = common::package(5, &format!(r#"<question price="1">{TEXT}</question>"#));
    fs::write(&siq, zip(&[("content.xml", good.as_bytes())])).unwrap();
    import(&siq, &packs).unwrap();
    import(&siq, &packs).unwrap();
    assert_eq!(names(&packs), ["Проба", "Проба 2"]);

    fs::write(
        &siq,
        zip(&[("content.xml", common::package(5, "").as_bytes())]),
    )
    .unwrap();
    assert!(matches!(
        import(&siq, &packs),
        Err(ImportError::NoQuestions)
    ));
    assert_eq!(names(&packs), ["Проба", "Проба 2"]);
}

#[test]
fn oversized_media_is_skipped_with_a_warning() {
    let temp = TempDir::new().unwrap();
    let siq = temp.path().join("in.siq");
    let xml = common::package(
        5,
        r#"<question price="1"><params><param name="question" type="content">
        <item type="image" isRef="True">a.png</item></param></params></question>"#,
    );
    let zeros = vec![0; 1 << 20];
    fs::write(
        &siq,
        zip(&[("content.xml", xml.as_bytes()), ("Images/a.png", &zeros)]),
    )
    .unwrap();
    let limits = Limits {
        max_media_file_bytes: 1000,
        ..Limits::default()
    };
    let imported = import_with_limits(&siq, &temp.path().join("packs"), limits).unwrap();
    assert!(
        imported
            .warnings
            .iter()
            .any(|w| w.message.contains("файл слишком большой"))
    );
    assert!(names(&imported.dir.join("media")).is_empty());
}

#[test]
fn tricky_texts_survive_saving() {
    let texts = [
        "null",
        "~",
        "1e3",
        "0x10",
        "2024-01-01",
        "- a",
        "? b",
        "&a *b",
        "!tag",
        "%x",
        "@x",
        "`x`",
        "a: b",
        "a #b",
        "'",
        "\"",
        "\\n",
        "{a",
        "[a",
        "|",
        ">",
        "---",
        "...",
        "a\nb",
        "a\n\n  b\n c",
        "x\u{a0}\u{2028}y\u{85}z",
        "a\tb",
        "😀 ёЙ",
        "=",
        "<<",
        "a:",
        ":",
        ",",
        "true",
    ];
    let long = "слово ".repeat(400);
    let texts = texts.iter().copied().chain([long.trim()]);
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;");
    let questions: String = texts
        .clone()
        .map(|text| {
            let text = escape(text);
            format!(
                r#"<question price="1"><info><comments>{text}</comments></info><params>
                <param name="question" type="content"><item>{text}</item></param></params>
                <right><answer>{text}</answer></right></question>"#
            )
        })
        .collect();
    let (pack, _) = table(&questions);
    for (question, text) in pack.rounds[0].themes[0].questions.iter().zip(texts) {
        assert_eq!(question.text, text);
        assert_eq!(question.answer, text);
        assert_eq!(question.comment.as_deref(), Some(text));
    }
}
