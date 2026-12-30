//! What the players and the host see on their devices in each phase.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use svoyak_core::{
    Auction, Bid, GameState, HostCommand, HostState, Phase, PlayerCommand, PlayerId, QuestionView,
    RoundKind,
};
use svoyak_room::{
    ActionStyle, HostPanel, InputKind, PanelAction, PanelInput, PanelSection, PlayerPanel,
};

const MAX_ANSWER_CHARS: usize = 200;
/// Large enough for any manual correction, small enough to never overflow a score.
const SCORE_LIMIT: i64 = 1_000_000_000;

/// A button on the host's screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostTap {
    Begin,
    NewGame,
    Game(HostCommand),
    /// Make the move for a player who said it aloud or lost connection.
    PlayFor(PlayerId, PlayerCommand),
    /// Take the final bets or answers as they are.
    StopWaiting,
    /// Take a player out of the room before the game.
    Remove(PlayerId),
    Menu(HostMenu),
}

/// Screens the host opens on top of the game.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostMenu {
    #[default]
    None,
    PickScore,
    EditScore(PlayerId),
    PickChooser,
    /// The only one that opens in the lobby.
    PickRemoved,
}

/// An input field; the typed value turns it into a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Bid,
    FinalBet,
    Answer,
    BidFor(PlayerId),
    Score(PlayerId),
}

pub fn encode(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("actions serialize to JSON")
}

pub fn decode<T: DeserializeOwned>(id: &str) -> Option<T> {
    serde_json::from_str(id).ok()
}

pub fn name(state: &GameState, id: PlayerId) -> &str {
    state
        .players
        .iter()
        .find(|p| p.id == id)
        .map_or("игрок", |p| &p.name)
}

fn score(state: &GameState, id: PlayerId) -> i64 {
    state
        .players
        .iter()
        .find(|p| p.id == id)
        .map_or(0, |p| p.score)
}

fn names(state: &GameState, ids: &[PlayerId]) -> String {
    ids.iter()
        .map(|id| name(state, *id))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whose single move the game is waiting for. Secret final moves are not included.
fn turn(phase: &Phase) -> Option<PlayerId> {
    match phase {
        Phase::Choosing { player }
        | Phase::CatPrice { player, .. }
        | Phase::FinalThemes { player, .. } => Some(*player),
        Phase::CatRecipient { from, .. } => Some(*from),
        Phase::Auction(auction) => Some(auction.turn),
        _ => None,
    }
}

fn message(title: impl Into<String>, note: impl Into<String>) -> PlayerPanel {
    PlayerPanel {
        title: title.into(),
        note: note.into(),
        ..PlayerPanel::default()
    }
}

/// `None` leaves the big button on the screen.
pub fn player_panel(state: &GameState, me: PlayerId) -> Option<PlayerPanel> {
    if let Phase::GameOver { winners } = &state.phase {
        return Some(match winners.contains(&me) {
            true if winners.len() == 1 => {
                message("Вы победили!", format!("Ваш счёт: {}", score(state, me)))
            }
            true => message("Вы среди победителей!", names(state, winners)),
            false => message(
                "Игра окончена",
                format!("Победа: {}", names(state, winners)),
            ),
        });
    }
    if state.paused {
        return Some(message("Пауза", "Ведущий скоро продолжит игру"));
    }
    if !state.players.iter().any(|p| p.id == me && p.active) {
        return Some(message("Вы смотрите", "В этом раунде вы не участвуете"));
    }
    if turn(&state.phase) == Some(me) {
        let input = match &state.phase {
            Phase::Auction(auction) => bid_input(auction, score(state, me), Field::Bid),
            _ => None,
        };
        let (title, note) = turn_text(state);
        return Some(PlayerPanel {
            title,
            note,
            sections: moves(state, |command| encode(&command)),
            input,
        });
    }
    let is_final = state.round.kind == RoundKind::Final;
    match &state.phase {
        Phase::RoundIntro => Some(message(&state.round.name, "Приготовьтесь")),
        Phase::Choosing { player } => {
            Some(message(format!("Выбирает {}", name(state, *player)), ""))
        }
        Phase::CatRecipient { from, .. } => Some(message(
            "Кот в мешке",
            format!("{} решает, кому его отдать", name(state, *from)),
        )),
        Phase::CatPrice { player, .. } => Some(message(
            "Кот в мешке",
            format!("{} выбирает цену", name(state, *player)),
        )),
        Phase::Auction(auction) => {
            let turn = name(state, auction.turn);
            Some(message(
                "Аукцион",
                format!("{}. Ставку делает {turn}", bid_text(state, auction)),
            ))
        }
        Phase::Reveal { .. } if is_final => Some(message("Ответы проверены", "Смотрите на табло")),
        Phase::Reveal { attempts, .. } => Some(match attempts.iter().find(|a| a.player == me) {
            Some(mine) => message(
                if mine.correct {
                    "Верно!"
                } else {
                    "Неверно"
                },
                match mine.delta {
                    0 => String::new(),
                    delta => format!("{delta:+}").replace('-', "−"),
                },
            ),
            None => message("Ответ на табло", ""),
        }),
        Phase::Reading { .. } | Phase::Buzzing { .. } | Phase::Answering { .. } => None,
        Phase::FinalThemes { player, .. } => Some(message(
            "Финал",
            format!("{} убирает тему", name(state, *player)),
        )),
        Phase::FinalBets { theme, waiting } if waiting.contains(&me) => Some(PlayerPanel {
            title: format!("Финал: {theme}"),
            note: format!("Ставку никто не увидит. Ваш счёт: {}", score(state, me)),
            sections: Vec::new(),
            input: Some(PanelInput {
                id: encode(&Field::FinalBet),
                label: format!("Ставка от 1 до {}", score(state, me)),
                submit: "Поставить".into(),
                kind: InputKind::Number {
                    min: 1,
                    max: score(state, me),
                    step: 1,
                },
            }),
        }),
        Phase::FinalBets { .. } => Some(message("Ставка принята", "Ждём остальных")),
        Phase::FinalAnswers { question, waiting } if waiting.contains(&me) => Some(PlayerPanel {
            title: question.theme.clone(),
            note: question.text.clone(),
            sections: Vec::new(),
            input: Some(PanelInput {
                id: encode(&Field::Answer),
                label: "Ваш ответ".into(),
                submit: "Ответить".into(),
                kind: InputKind::Text {
                    max_chars: MAX_ANSWER_CHARS,
                },
            }),
        }),
        Phase::FinalAnswers { .. } => Some(message("Ответ принят", "Ждём остальных")),
        Phase::FinalJudging { .. } => Some(message("Ведущий проверяет ответы", "")),
        Phase::GameOver { .. } => None,
    }
}

/// Title and explanation for the player whose move it is.
fn turn_text(state: &GameState) -> (String, String) {
    match &state.phase {
        Phase::Choosing { .. } => ("Выберите вопрос".into(), String::new()),
        Phase::CatRecipient { theme, .. } => {
            ("Кот в мешке: кому отдать?".into(), format!("Тема: {theme}"))
        }
        Phase::CatPrice { theme, .. } => ("Выберите цену вопроса".into(), format!("Тема: {theme}")),
        Phase::Auction(auction) => (
            "Аукцион: ваша ставка".into(),
            format!("Тема: {}. {}", auction.theme, bid_text(state, auction)),
        ),
        Phase::FinalThemes { .. } => (
            "Уберите одну тему".into(),
            "Останется та, которую сыграют".into(),
        ),
        _ => Default::default(),
    }
}

fn bid_text(state: &GameState, auction: &Auction) -> String {
    match auction.leader {
        Some(leader) => format!(
            "Больше всех ставит {}: {}",
            name(state, leader),
            auction.high_bid
        ),
        None => "Ставок ещё нет".into(),
    }
}

/// Buttons for the move the game is waiting for.
fn moves(state: &GameState, id: impl Fn(PlayerCommand) -> String) -> Vec<PanelSection> {
    let button = |command, label: String| PanelAction::new(id(command), label, ActionStyle::Plain);
    let single = |actions| {
        vec![PanelSection {
            title: String::new(),
            actions,
        }]
    };
    match &state.phase {
        Phase::Choosing { .. } => {
            let themes = state
                .board
                .iter()
                .enumerate()
                .map(|(theme, row)| PanelSection {
                    title: row.name.clone(),
                    actions: (row.cells.iter().enumerate())
                        .filter(|(_, cell)| !cell.played)
                        .map(|(question, cell)| {
                            button(
                                PlayerCommand::Choose { theme, question },
                                cell.price.to_string(),
                            )
                        })
                        .collect(),
                });
            themes
                .filter(|section| !section.actions.is_empty())
                .collect()
        }
        Phase::CatRecipient { candidates, .. } => {
            let give =
                |to: &PlayerId| button(PlayerCommand::GiveCat { to: *to }, name(state, *to).into());
            single(candidates.iter().map(give).collect())
        }
        Phase::CatPrice { options, .. } => {
            let price = |price: &i64| {
                button(
                    PlayerCommand::SetCatPrice { price: *price },
                    price.to_string(),
                )
            };
            single(options.iter().map(price).collect())
        }
        Phase::Auction(auction) => {
            let bid = |bid, label: String| button(PlayerCommand::Bid { bid }, label);
            let score = score(state, auction.turn);
            let minimum = auction.min_bid.filter(|min| *min < score);
            let mut actions: Vec<_> = minimum
                .map(|min| bid(Bid::Amount(min), min.to_string()))
                .into_iter()
                .collect();
            if auction.can_all_in {
                actions.push(bid(Bid::AllIn, format!("Ва-банк: {score}")));
            }
            if auction.can_pass {
                actions.push(bid(Bid::Pass, "Пас".into()));
            }
            single(actions)
        }
        Phase::FinalThemes { themes, .. } => {
            let left = themes
                .iter()
                .enumerate()
                .filter(|(_, theme)| !theme.removed);
            let remove = |(theme, t): (usize, &svoyak_core::FinalTheme)| {
                button(PlayerCommand::RemoveFinalTheme { theme }, t.name.clone())
            };
            single(left.map(remove).collect())
        }
        _ => Vec::new(),
    }
}

/// `None` if there is nothing to choose between the smallest bid and going all in.
fn bid_input(auction: &Auction, score: i64, field: Field) -> Option<PanelInput> {
    let min = auction.min_bid?;
    let step = auction.step.max(1);
    let max = min + (score - 1 - min).div_euclid(step) * step;
    (max > min).then(|| PanelInput {
        id: encode(&field),
        label: format!("Своя ставка от {min} до {max}, шаг {step}"),
        submit: "Поставить".into(),
        kind: InputKind::Number { min, max, step },
    })
}

pub fn spectator_panel() -> PlayerPanel {
    message("Партия уже идёт", "Вы сможете войти в следующую")
}

pub fn lobby_host_panel(
    pack: Option<&str>,
    players: &[(PlayerId, &str)],
    error: &str,
    menu: HostMenu,
) -> HostPanel {
    if menu == HostMenu::PickRemoved && !players.is_empty() {
        let remove =
            |(id, name): &(PlayerId, &str)| tap(HostTap::Remove(*id), *name, ActionStyle::Plain);
        let back = tap(HostTap::Menu(HostMenu::None), "Назад", ActionStyle::Plain);
        return HostPanel {
            title: "Кого убрать из комнаты?".into(),
            actions: players.iter().map(remove).chain([back]).collect(),
            ..HostPanel::default()
        };
    }
    let Some(pack) = pack else {
        return HostPanel {
            title: "Пак ещё не выбран".into(),
            note: "Выберите его на компьютере с табло".into(),
            ..HostPanel::default()
        };
    };
    let note = match (error, players.len()) {
        ("", 0) => "Ждём игроков: они входят по QR-коду с табло".into(),
        ("", n) => format!("Игроков в комнате: {n}"),
        (error, _) => format!("Не удалось начать: {error}"),
    };
    let actions = vec![
        tap(HostTap::Begin, "Начать игру", ActionStyle::Primary),
        tap(
            HostTap::Menu(HostMenu::PickRemoved),
            "Убрать игрока",
            ActionStyle::Plain,
        ),
    ];
    HostPanel {
        title: pack.into(),
        note,
        actions: if players.is_empty() {
            Vec::new()
        } else {
            actions
        },
        ..HostPanel::default()
    }
}

fn tap(tap: HostTap, label: impl Into<String>, style: ActionStyle) -> PanelAction {
    PanelAction::new(encode(&tap), label, style)
}

pub fn host_panel(host: &HostState, menu: HostMenu) -> HostPanel {
    let state = &host.game;
    let back = || tap(HostTap::Menu(HostMenu::None), "Назад", ActionStyle::Plain);
    let pick = |choose: &dyn Fn(PlayerId) -> HostTap, active_only: bool| {
        let players = state.players.iter().filter(|p| p.active || !active_only);
        players
            .map(|p| tap(choose(p.id), p.name.clone(), ActionStyle::Plain))
            .chain([back()])
            .collect()
    };
    match menu {
        HostMenu::None | HostMenu::PickRemoved => {}
        HostMenu::PickScore => {
            return HostPanel {
                title: "Чей счёт исправить?".into(),
                actions: pick(&|id| HostTap::Menu(HostMenu::EditScore(id)), false),
                ..HostPanel::default()
            };
        }
        HostMenu::PickChooser => {
            return HostPanel {
                title: "Кто выбирает вопрос?".into(),
                actions: pick(
                    &|player| HostTap::Game(HostCommand::SetChooser { player }),
                    true,
                ),
                ..HostPanel::default()
            };
        }
        HostMenu::EditScore(player) => {
            return HostPanel {
                title: format!("{}: сейчас {}", name(state, player), score(state, player)),
                actions: vec![back()],
                input: Some(PanelInput {
                    id: encode(&Field::Score(player)),
                    label: "Новый счёт".into(),
                    submit: "Исправить".into(),
                    kind: InputKind::Number {
                        min: -SCORE_LIMIT,
                        max: SCORE_LIMIT,
                        step: 1,
                    },
                }),
                ..HostPanel::default()
            };
        }
    }

    let mut panel = HostPanel {
        title: host_title(state),
        note: host_note(host),
        actions: host
            .actions
            .iter()
            .map(|command| host_action(state, command))
            .collect(),
        ..HostPanel::default()
    };
    if let Some(key) = &host.answer {
        panel.question = if key.text.is_empty() {
            "Вопрос на табло".into()
        } else {
            key.text.clone()
        };
        panel.answer = key.answer.clone();
    }
    let leave = tap(HostTap::NewGame, "Закончить партию", ActionStyle::Plain)
        .confirmed("Закончить партию? Счёт пропадёт, все вернутся в комнату.");
    if state.paused {
        panel.actions.push(leave);
        return panel;
    }
    if let Some(player) = turn(&state.phase) {
        panel.sections = moves(state, |command| encode(&HostTap::PlayFor(player, command)));
        if let Phase::Auction(auction) = &state.phase {
            panel.input = bid_input(auction, score(state, player), Field::BidFor(player));
        }
    }
    match &state.phase {
        Phase::FinalBets { .. } | Phase::FinalAnswers { .. } => {
            panel.actions.insert(
                0,
                tap(
                    HostTap::StopWaiting,
                    "Больше не ждать",
                    ActionStyle::Primary,
                ),
            );
        }
        Phase::GameOver { .. } => {
            panel
                .actions
                .push(tap(HostTap::NewGame, "Новая партия", ActionStyle::Primary));
        }
        _ => {}
    }
    let is_final = state.round.kind == RoundKind::Final;
    let between_questions =
        matches!(state.phase, Phase::RoundIntro | Phase::Choosing { .. }) && !is_final;
    if between_questions {
        panel.actions.push(tap(
            HostTap::Menu(HostMenu::PickChooser),
            "Кто выбирает",
            ActionStyle::Plain,
        ));
    }
    if between_questions || matches!(state.phase, Phase::Reveal { .. }) {
        panel.actions.push(tap(
            HostTap::Menu(HostMenu::PickScore),
            "Исправить счёт",
            ActionStyle::Plain,
        ));
    }
    if between_questions {
        panel.actions.push(leave);
    }
    panel
}

fn host_title(state: &GameState) -> String {
    let question = |q: &QuestionView| match q.price {
        Some(price) => format!("{}, {price}", q.theme),
        None => q.theme.clone(),
    };
    match &state.phase {
        Phase::Reading { question: q }
        | Phase::Buzzing { question: q, .. }
        | Phase::Answering { question: q, .. }
        | Phase::Reveal { question: q, .. }
        | Phase::FinalAnswers { question: q, .. }
        | Phase::FinalJudging { question: q, .. } => question(q),
        Phase::CatRecipient { theme, .. } | Phase::CatPrice { theme, .. } => {
            format!("Кот в мешке: {theme}")
        }
        Phase::Auction(auction) => format!("Аукцион: {}", auction.theme),
        Phase::FinalBets { theme, .. } => format!("Финал: {theme}"),
        Phase::GameOver { winners } => format!("Победа: {}", names(state, winners)),
        Phase::RoundIntro | Phase::Choosing { .. } | Phase::FinalThemes { .. } => {
            state.round.name.clone()
        }
    }
}

fn host_note(host: &HostState) -> String {
    let state = &host.game;
    if state.paused {
        return "Пауза".into();
    }
    if let Some(player) = turn(&state.phase) {
        let bid = match &state.phase {
            Phase::Auction(auction) => format!("{}. ", bid_text(state, auction)),
            _ => String::new(),
        };
        return format!(
            "{bid}Ходит {}. Можно сделать ход за игрока",
            name(state, player)
        );
    }
    let hints = host.answer.iter().flat_map(|key| {
        let accept =
            (!key.accept.is_empty()).then(|| format!("Можно засчитать: {}", key.accept.join(", ")));
        [accept, key.host_note.clone(), key.comment.clone()]
            .into_iter()
            .flatten()
    });
    let now = match &state.phase {
        Phase::Answering {
            player,
            given: Some(given),
            ..
        } => Some(format!("{}: «{given}»", name(state, *player))),
        Phase::Answering { player, .. } => Some(format!("Отвечает {}", name(state, *player))),
        Phase::FinalBets { waiting, .. } => Some(format!("Ждём ставки: {}", names(state, waiting))),
        Phase::FinalAnswers { waiting, .. } => {
            Some(format!("Ждём ответы: {}", names(state, waiting)))
        }
        Phase::FinalJudging { player, given, .. } => {
            let bet = host
                .final_sheets
                .iter()
                .find(|s| s.player == *player)
                .and_then(|s| s.bet);
            Some(format!(
                "{}: «{given}», ставка {}",
                name(state, *player),
                bet.unwrap_or(1)
            ))
        }
        _ => None,
    };
    let clip = state
        .media_playing
        .then(|| "Играет ролик, время пойдёт после него".to_owned());
    clip.into_iter()
        .chain(now)
        .chain(hints)
        .collect::<Vec<_>>()
        .join("\n")
}

fn host_action(state: &GameState, command: &HostCommand) -> PanelAction {
    let (label, style) = match command {
        // The game goes on by itself, these only speed it up.
        HostCommand::Continue if state.media_playing => {
            ("Остановить ролик".into(), ActionStyle::Plain)
        }
        HostCommand::Continue => match &state.phase {
            Phase::RoundIntro => ("Начать раунд".into(), ActionStyle::Primary),
            Phase::Reading { .. } => ("Открыть кнопки".into(), ActionStyle::Plain),
            Phase::Buzzing { .. } => ("Показать ответ".into(), ActionStyle::Plain),
            _ => ("Дальше".into(), ActionStyle::Primary),
        },
        HostCommand::Judge { correct: true } => ("Верно".into(), ActionStyle::Correct),
        HostCommand::Judge { correct: false } => ("Неверно".into(), ActionStyle::Wrong),
        HostCommand::Rejudge { attempt, correct } => {
            let player = match &state.phase {
                Phase::Reveal { attempts, .. } => {
                    attempts.get(*attempt).map(|a| name(state, a.player))
                }
                _ => None,
            };
            let verdict = if *correct {
                "засчитать"
            } else {
                "не засчитывать"
            };
            (
                format!("{}: {verdict}", player.unwrap_or("игрок")),
                ActionStyle::Plain,
            )
        }
        HostCommand::CancelQuestion => ("Снять вопрос".into(), ActionStyle::Plain),
        HostCommand::EndRound => ("Закончить раунд".into(), ActionStyle::Plain),
        HostCommand::Pause => ("Пауза".into(), ActionStyle::Plain),
        HostCommand::Resume => ("Продолжить".into(), ActionStyle::Primary),
        // The core does not offer these: the host picks a player in a menu first.
        HostCommand::SetChooser { .. } | HostCommand::SetScore { .. } => {
            ("Изменить".into(), ActionStyle::Plain)
        }
    };
    let action = tap(HostTap::Game(command.clone()), label, style);
    match command {
        HostCommand::CancelQuestion => action.confirmed("Снять вопрос? Очки за него вернутся."),
        HostCommand::EndRound => {
            action.confirmed("Закончить раунд? Оставшиеся вопросы не сыграют.")
        }
        _ => action,
    }
}
