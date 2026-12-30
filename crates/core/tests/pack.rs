use svoyak_core::{Pack, PackError, QuestionType, Section};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/example");

fn problems(source: &str) -> Vec<String> {
    match Pack::from_yaml(source) {
        Err(PackError::Invalid(list)) => list.iter().map(ToString::to_string).collect(),
        other => panic!("expected content errors, got {other:?}"),
    }
}

#[test]
fn example_loads_and_survives_saving() {
    let pack = Pack::load(EXAMPLE).unwrap();
    assert_eq!(pack.rounds.len(), 2);
    assert_eq!(
        pack.rounds[0].themes[2].questions[1].kind,
        QuestionType::Cat
    );
    // A number in an answer is read as text.
    assert_eq!(pack.rounds[1].themes[1].questions[1].answer, "64");
    assert_eq!(Pack::from_yaml(&pack.to_yaml().unwrap()).unwrap(), pack);
}

#[test]
fn prices_default_to_classic_ones() {
    let pack = Pack::from_yaml(
        r#"
format: 1
title: Т
rounds:
  - name: Один
    themes: [{name: А, questions: [{text: в, answer: о}, {text: в, answer: о, price: 77}]}]
  - name: Два
    themes: [{name: А, questions: [{text: в, answer: о}, {text: в, answer: о}]}]
"#,
    )
    .unwrap();
    assert_eq!(pack.rounds[0].price(0, 0, 0), 100);
    assert_eq!(pack.rounds[0].price(0, 0, 1), 77);
    assert_eq!(pack.rounds[1].price(1, 0, 1), 400);
}

#[test]
fn reports_every_problem_with_its_place() {
    let found = problems(
        r#"
format: 9
title: " "
rules: {timers: {buzz: 0}, auction_step: 0}
rounds:
  - name: Один
    prices: [100, -5]
    themes:
      - name: А
        questions:
          - {text: в, answer: ""}
          - {answer: о}
          - {text: в, answer: о, cat_price: 100}
          - {text: в, answer: о, media: {image: ../secret.png}}
      - {name: а, questions: []}
final:
  themes:
    - name: Ф
      questions: [{text: в, answer: о, type: auction}, {text: в, answer: о}]
"#,
    );
    for expected in [
        "format: версия 9 не поддерживается, нужна 2",
        "title: пустое название",
        "rules.timers.buzz: нужно число секунд от 0.1 до 86400 или null",
        "rules.auction_step: шаг должен быть больше нуля",
        "раунд 1: цена -5 должна быть больше нуля",
        "раунд 1, тема 1 «А»: вопросов 4, а цен в prices только 2",
        "раунд 1, тема 1 «А», вопрос 1: нет ответа",
        "раунд 1, тема 1 «А», вопрос 2: нет ни текста, ни файла вопроса",
        "раунд 1, тема 1 «А», вопрос 3: cat_theme и cat_price работают только с type: cat",
        "раунд 1, тема 1 «А», вопрос 4: путь «../secret.png» должен вести внутрь папки пака",
        "раунд 1, тема 2 «а»: тема с таким названием уже есть",
        "раунд 1, тема 2 «а»: нет вопросов",
        "финал, тема 1 «Ф»: в финальной теме должен быть один вопрос",
        "финал, тема 1 «Ф», вопрос 1: спецвопросы бывают только в обычных раундах",
    ] {
        assert!(
            found.iter().any(|p| p == expected),
            "missing «{expected}» in {found:#?}"
        );
    }
    assert_eq!(found.len(), 14, "{found:#?}");
}

#[test]
fn syntax_errors_name_the_line_and_field() {
    let error = Pack::from_yaml("format: 1\ntitle: Т\nraunds: []\n").unwrap_err();
    let text = error.to_string();
    assert!(matches!(error, PackError::Syntax(_)));
    assert!(text.contains("raunds") && text.contains('3'), "{text}");
}

#[test]
fn missing_media_file_is_reported() {
    let dir = std::env::temp_dir().join(format!("svoyak-pack-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("pack.yaml"),
        "format: 1\ntitle: Т\nrounds: [{name: Р, themes: [{name: А, questions: [{media: {image: cat.png}, answer: о}]}]}]\n",
    )
    .unwrap();
    let error = Pack::load(&dir).unwrap_err().to_string();
    assert!(error.contains("вопрос 1: нет файла «cat.png»"), "{error}");
    std::fs::write(dir.join("cat.png"), "").unwrap();
    assert!(Pack::load(&dir).is_ok());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn reports_empty_sections_and_bad_final_prices() {
    let found = problems(
        r#"
format: 1
title: Т
rounds:
  - {name: "", themes: []}
  - name: Два
    themes: [{name: " ", questions: [{text: в, answer: о, price: 0}]}]
final:
  themes: [{name: Ф, questions: [{text: в, answer: о, price: 100}]}]
"#,
    );
    assert_eq!(
        found,
        [
            "раунд 1: пустое название",
            "раунд 1: нет ни одной темы",
            "раунд 2, тема 1 « »: пустое название",
            "финал, тема 1 «Ф»: в финале цен нет, игроки делают ставки",
            "раунд 2, тема 1 « », вопрос 1: price должна быть больше нуля",
        ]
    );
    assert_eq!(
        problems("format: 1\ntitle: Т\nrounds: []\n"),
        ["rounds: нужен хотя бы один раунд"]
    );
}

#[test]
fn loads_a_file_directly_and_reports_a_missing_one() {
    assert!(Pack::load(format!("{EXAMPLE}/pack.yaml")).is_ok());
    let missing = Pack::load(format!("{EXAMPLE}/nothing.yaml"));
    assert!(matches!(missing, Err(PackError::Io(_))));
}

#[test]
fn unfinished_pack_opens_with_problems_that_point_to_their_place() {
    let source =
        "format: 1\ntitle: Т\nrounds: [{name: Р, themes: [{name: А, questions: [{text: в}]}]}]\n";
    let pack = Pack::parse(source).unwrap();
    let problems = pack.problems();
    assert_eq!(problems.len(), 1);
    let at = problems[0].at;
    assert_eq!(at.section, Section::Rounds);
    assert_eq!(
        (at.round, at.theme, at.question),
        (Some(0), Some(0), Some(0))
    );
}

#[test]
fn old_packs_get_a_longer_time_to_press_unless_they_set_their_own() {
    let load = |format: u32, timers: &str| {
        let source =
            format!("format: {format}\ntitle: Т\nrules: {{timers: {{{timers}}}}}\nrounds: []\n");
        let pack = Pack::parse(&source).unwrap();
        assert_eq!(pack.format, svoyak_core::FORMAT);
        pack.rules.timers.buzz
    };
    assert_eq!(load(1, "buzz: 3.0, reading: null"), Some(10.0));
    assert_eq!(load(1, "buzz: 5"), Some(5.0));
    assert_eq!(load(1, "buzz: null"), None);
    assert_eq!(load(2, "buzz: 3"), Some(3.0));
}
