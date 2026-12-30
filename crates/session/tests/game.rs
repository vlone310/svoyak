//! Whole games played by simulated phones over real WebSocket connections.

use std::{collections::BTreeSet, net::Ipv4Addr, sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use svoyak_core::{GameState, HostCommand, Pack, Phase, RoundKind};
use svoyak_room::{RoomConfig, RoomHandle, RoomServer};
use svoyak_session::{Session, SessionState};
use tokio::{
    net::TcpStream,
    sync::watch,
    time::{sleep, timeout},
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

fn example_pack() -> Pack {
    Pack::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/example")).unwrap()
}

/// One round with two questions and a final with a single theme.
fn short_pack(rules: &str) -> Pack {
    let yaml = format!(
        r#"
format: 1
title: Короткий
rules: {rules}
rounds:
  - name: Раунд
    prices: [100, 200]
    themes:
      - name: Тема
        questions:
          - {{ text: Первый, answer: Тайна-один }}
          - {{ text: Второй, answer: Тайна-два }}
final:
  themes:
    - name: Финальная
      questions:
        - {{ text: Последний, answer: Тайна-три }}
"#
    );
    Pack::from_yaml(&yaml).unwrap()
}

struct Table {
    server: RoomServer,
    room: RoomHandle,
    session: Session,
    state: watch::Receiver<SessionState>,
}

impl Table {
    async fn new(pack: impl Into<Option<Pack>>) -> Self {
        let server = RoomServer::bind((Ipv4Addr::LOCALHOST, 0).into())
            .await
            .unwrap();
        let room = server.create_room(RoomConfig::default());
        let session = Session::start(&server, room.clone(), pack.into(), None);
        let state = session.state();
        Self {
            server,
            room,
            session,
            state,
        }
    }

    async fn until(&mut self, wanted: impl FnMut(&SessionState) -> bool) -> SessionState {
        let found = timeout(Duration::from_secs(10), self.state.wait_for(wanted)).await;
        found
            .expect("the game did not reach the expected state")
            .unwrap()
            .clone()
    }

    async fn until_phase(&mut self, wanted: impl Fn(&Phase) -> bool) -> GameState {
        self.until(|s| s.game.as_ref().is_some_and(|g| wanted(&g.phase)))
            .await
            .game
            .unwrap()
    }

    async fn device(&self) -> Device {
        let url = self
            .server
            .join_url(&self.room, None)
            .replace("http://", "ws://")
            + "/ws";
        Device {
            socket: connect_async(url).await.unwrap().0,
            received: String::new(),
            tapped: Value::Null,
        }
    }

    async fn player(&self, name: &str) -> Device {
        let mut device = self.device().await;
        device
            .send(json!({"type": "join", "name": name, "token": null}))
            .await;
        device.until("welcome", |_| true).await;
        device
    }

    async fn host(&self) -> Device {
        let mut device = self.device().await;
        device
            .send(json!({"type": "join_host", "key": self.room.host_key()}))
            .await;
        device.until("welcome_host", |_| true).await;
        device
    }
}

struct Device {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    received: String,
    /// The panel tapped last. It comes once more right after the tap, before the
    /// app replaces it, and must not be tapped again.
    tapped: Value,
}

fn buttons(panel: &Value) -> Vec<&Value> {
    let grouped = panel["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["actions"].as_array());
    panel["actions"]
        .as_array()
        .into_iter()
        .chain(grouped)
        .flatten()
        .collect()
}

impl Device {
    async fn send(&mut self, message: Value) {
        self.socket
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
    }

    async fn next(&mut self) -> Option<Value> {
        loop {
            match timeout(Duration::from_secs(10), self.socket.next())
                .await
                .ok()??
            {
                Ok(Message::Text(text)) => {
                    self.received.push_str(&text);
                    return Some(serde_json::from_str(&text).unwrap());
                }
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    async fn until(&mut self, kind: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let message = self.next().await.expect("the device got no such message");
            if message["type"] == kind && wanted(&message) {
                return message;
            }
        }
    }

    /// Waits for a button whose label starts with `label` and taps it.
    async fn tap(&mut self, kind: &str, label: &str) {
        let find = |m: &Value| {
            let found = buttons(&m["panel"])
                .into_iter()
                .find(|b| b["label"].as_str().unwrap().starts_with(label));
            found.map(|b| b["id"].clone())
        };
        let tapped = self.tapped.take();
        let message = self
            .until(kind, |m| m["panel"] != tapped && find(m).is_some())
            .await;
        self.tapped = message["panel"].clone();
        let action = kind.replace("state", "action");
        let action = if action == "action" {
            "player_action"
        } else {
            &action
        };
        self.send(json!({"type": action, "id": find(&message), "value": null, "revision": message["revision"]})).await;
    }

    async fn press_when_lit(&mut self) {
        self.until("state", |m| m["phase"]["name"] == "open").await;
        sleep(Duration::from_millis(230)).await;
        self.send(json!({"type": "press", "at": null})).await;
    }
}

/// Plays every move the phone offers: first button or the smallest number.
async fn play_along(mut device: Device, reaction_ms: u64) -> String {
    while let Some(m) = device.next().await {
        if m["type"] != "state" {
            continue;
        }
        let panel = &m["panel"];
        if m["phase"]["name"] == "open" && m["you"]["pressed"] == false && panel.is_null() {
            sleep(Duration::from_millis(210 + reaction_ms)).await;
            device.send(json!({"type": "press", "at": null})).await;
        } else if let Some(button) = buttons(panel).first() {
            let tap = json!({"type": "player_action", "id": button["id"], "value": null, "revision": m["revision"]});
            device.send(tap).await;
        } else if !panel["input"].is_null() {
            let value = match panel["input"]["kind"]["type"].as_str() {
                Some("number") => panel["input"]["kind"]["min"].to_string(),
                _ => "мой ответ".to_owned(),
            };
            let id = &panel["input"]["id"];
            device
                .send(json!({"type": "player_action", "id": id, "value": value, "revision": m["revision"]}))
                .await;
        }
    }
    device.received
}

#[tokio::test]
async fn whole_example_game_from_lobby_to_winner() {
    let pack = example_pack();
    let mut secrets = BTreeSet::new();
    let themes = pack
        .rounds
        .iter()
        .flat_map(|r| &r.themes)
        .chain(&pack.final_round.as_ref().unwrap().themes);
    for question in themes.flat_map(|t| &t.questions) {
        secrets.insert(question.answer.clone());
    }
    // Short numbers also occur in ids and prices.
    secrets.retain(|answer| answer.parse::<i64>().is_err());

    let mut table = Table::new(pack).await;
    let mut phones = Vec::new();
    for (i, name) in ["Анна", "Борис", "Вера"].into_iter().enumerate() {
        phones.push(tokio::spawn(play_along(
            table.player(name).await,
            i as u64 * 15,
        )));
    }
    let mut host = table.host().await;
    let kinds = Arc::new(std::sync::Mutex::new(BTreeSet::new()));
    let seen = kinds.clone();
    let mut watched = table.session.state();
    tokio::spawn(async move {
        while watched.changed().await.is_ok() {
            if let Some(game) = &watched.borrow_and_update().game {
                let phase = serde_json::to_value(&game.phase).unwrap();
                seen.lock()
                    .unwrap()
                    .insert(phase["type"].as_str().unwrap().to_owned());
            }
        }
    });

    let host = tokio::spawn(async move {
        host.tap("host_state", "Начать игру").await;
        while let Some(m) = host.next().await {
            let Some(first) = buttons(&m["panel"])
                .first()
                .copied()
                .filter(|_| m["type"] == "host_state")
            else {
                continue;
            };
            // Everyone answers correctly; the players make their own moves.
            let label = first["label"].as_str().unwrap();
            let mine = ["Начать раунд", "Верно", "Дальше"];
            if mine.iter().any(|l| label.starts_with(l)) {
                let tap = json!({"type": "host_action", "id": first["id"], "value": null, "revision": m["revision"]});
                host.send(tap).await;
            }
            if label == "Новая партия" {
                return;
            }
        }
        panic!("the host lost connection");
    });

    let finished = timeout(Duration::from_secs(60), async {
        table
            .state
            .wait_for(|s| matches!(&s.game, Some(g) if matches!(g.phase, Phase::GameOver { .. })))
            .await
            .map(|s| s.clone())
    });
    let game = finished
        .await
        .expect("the game got stuck")
        .unwrap()
        .game
        .unwrap();
    assert!(game.players.iter().any(|p| p.score > 0));
    host.await.unwrap();
    for phase in [
        "auction",
        "cat_recipient",
        "cat_price",
        "final_themes",
        "final_bets",
        "final_answers",
        "final_judging",
    ] {
        assert!(
            kinds.lock().unwrap().contains(phase),
            "{phase} was never played"
        );
    }

    table.server.close_room(table.room.code());
    for phone in phones {
        let received = phone.await.unwrap();
        for secret in &secrets {
            assert!(
                !received.contains(secret.as_str()),
                "a phone received the answer {secret}"
            );
        }
        assert!(!received.contains("Тема: Финал"));
    }
}

#[tokio::test]
async fn wrong_answer_passes_the_question_and_scores_reach_phones() {
    let mut table = Table::new(short_pack("{ timers: { reading: 0.5, buzz: 1.5 } }")).await;
    let mut anna = table.player("Анна").await;
    let mut boris = table.player("Борис").await;
    let mut host = table.host().await;
    host.tap("host_state", "Начать игру").await;
    host.tap("host_state", "Начать раунд").await;
    anna.tap("state", "100").await;
    anna.press_when_lit().await;
    host.tap("host_state", "Неверно").await;
    anna.until("state", |m| {
        m["you"]["excluded"] == true && m["phase"]["name"] == "open"
    })
    .await;
    boris
        .until("state", |m| m["phase"]["name"] == "answering")
        .await;
    boris.press_when_lit().await;
    host.tap("host_state", "Верно").await;
    let game = table
        .until_phase(|p| matches!(p, Phase::Reveal { .. }))
        .await;
    assert_eq!(
        game.players.iter().map(|p| p.score).collect::<Vec<_>>(),
        [-100, 100]
    );
    boris
        .until("state", |m| {
            m["players"][1]["score"] == 100 && m["players"][0]["score"] == -100
        })
        .await;

    // Nobody presses the second question: the room closes it by the timer.
    host.tap("host_state", "Дальше").await;
    boris.tap("state", "200").await;
    let game = table
        .until_phase(|p| matches!(p, Phase::Reveal { attempts, .. } if attempts.is_empty()))
        .await;
    assert_eq!(game.players[1].score, 100);
}

#[tokio::test]
async fn false_start_blocks_the_player() {
    let mut table = Table::new(short_pack(
        "{ false_starts: true, timers: { reading: 1, buzz: 10, false_start: 2 } }",
    ))
    .await;
    let mut anna = table.player("Анна").await;
    let mut host = table.host().await;
    host.tap("host_state", "Начать игру").await;
    host.tap("host_state", "Начать раунд").await;
    anna.tap("state", "100").await;
    anna.until("state", |m| m["phase"]["name"] == "reading")
        .await;
    anna.send(json!({"type": "press", "at": null})).await;
    table
        .until(|s| s.game.as_ref().is_some_and(|g| g.players[0].locked_ms > 0))
        .await;
    anna.press_when_lit().await; // still blocked
    sleep(Duration::from_millis(900)).await;
    assert!(matches!(
        table.state.borrow().game.as_ref().unwrap().phase,
        Phase::Buzzing { .. }
    ));
    anna.send(json!({"type": "press", "at": null})).await;
    table
        .until_phase(|p| matches!(p, Phase::Answering { .. }))
        .await;
}

#[tokio::test]
async fn host_moves_for_a_player_and_corrects_the_score() {
    let mut table = Table::new(short_pack("{}")).await;
    let _anna = table.player("Анна").await;
    let mut host = table.host().await;
    host.tap("host_state", "Начать игру").await;
    host.tap("host_state", "Исправить счёт").await;
    host.tap("host_state", "Анна").await;
    let edit = host
        .until("host_state", |m| !m["panel"]["input"].is_null())
        .await;
    let input = &edit["panel"]["input"]["id"];
    host.send(
        json!({"type": "host_action", "id": input, "value": "700", "revision": edit["revision"]}),
    )
    .await;
    table
        .until(|s| s.game.as_ref().is_some_and(|g| g.players[0].score == 700))
        .await;
    host.tap("host_state", "Начать раунд").await;
    host.tap("host_state", "200").await;
    let game = table
        .until_phase(|p| matches!(p, Phase::Buzzing { .. }))
        .await;
    assert!(game.board[0].cells[1].played);
}

#[tokio::test]
async fn final_takes_the_draft_when_time_runs_out() {
    let mut table = Table::new(short_pack("{ timers: { reading: 0.5, final_answer: 1 } }")).await;
    let mut anna = table.player("Анна").await;
    let mut host = table.host().await;
    table.until(|s| s.players.len() == 1).await;
    table.session.begin();
    table.session.host(HostCommand::Continue);
    table
        .until_phase(|p| matches!(p, Phase::Choosing { .. }))
        .await;
    let id = table.state.borrow().players[0].id;
    table.session.host(HostCommand::SetScore {
        player: id,
        score: 500,
    });
    table.session.host(HostCommand::EndRound);
    table.session.host(HostCommand::Continue);
    let bet = anna
        .until("state", |m| m["panel"]["input"]["kind"]["type"] == "number")
        .await;
    let send = |value: &str| json!({"type": "player_action", "id": bet["panel"]["input"]["id"], "value": value, "revision": bet["revision"]});
    anna.send(send("501")).await; // more than the score, dropped by the room
    anna.send(send("500")).await;
    let ask = anna
        .until("state", |m| m["panel"]["input"]["kind"]["type"] == "text")
        .await;
    let input = &ask["panel"]["input"]["id"];
    anna.send(json!({"type": "player_draft", "id": input, "value": "недопис", "revision": ask["revision"]})).await;
    let game = table
        .until_phase(|p| matches!(p, Phase::FinalJudging { .. }))
        .await;
    assert_eq!(game.round.kind, RoundKind::Final);
    assert!(matches!(game.phase, Phase::FinalJudging { given, .. } if given == "недопис"));
    host.tap("host_state", "Верно").await;
    host.tap("host_state", "Дальше").await;
    host.tap("host_state", "Новая партия").await;
    let lobby = table.until(|s| s.game.is_none()).await;
    assert_eq!(lobby.players.len(), 1);
}

#[tokio::test]
async fn player_who_left_returns_by_name_and_newcomers_only_watch() {
    let mut table = Table::new(short_pack("{}")).await;
    let mut anna = table.player("Анна").await;
    let mut host = table.host().await;
    host.tap("host_state", "Начать игру").await;
    table.until(|s| s.game.is_some()).await;
    anna.send(json!({"type": "leave"})).await;
    table.until(|s| !s.players[0].connected).await;

    let mut guest = table.player("Гость").await;
    guest
        .until("state", |m| m["panel"]["title"] == "Партия уже идёт")
        .await;
    let mut anna = table.player("анна").await;
    let state = table.until(|s| s.players[0].connected).await;
    assert_eq!(state.players.len(), 1);
    host.tap("host_state", "Начать раунд").await;
    anna.tap("state", "100").await;
    guest.send(json!({"type": "press", "at": null})).await;
    anna.press_when_lit().await;
    let game = table
        .until_phase(|p| matches!(p, Phase::Answering { .. }))
        .await;
    assert!(matches!(game.phase, Phase::Answering { player, .. } if player == state.players[0].id));
}

#[tokio::test]
async fn pause_keeps_the_buttons_dark() {
    let mut table = Table::new(short_pack("{ timers: { buzz: 10 } }")).await;
    let mut anna = table.player("Анна").await;
    let mut host = table.host().await;
    host.tap("host_state", "Начать игру").await;
    host.tap("host_state", "Начать раунд").await;
    anna.tap("state", "100").await;
    host.tap("host_state", "Пауза").await;
    anna.until("state", |m| {
        m["panel"]["title"] == "Пауза" && m["phase"]["name"] == "idle"
    })
    .await;
    anna.send(json!({"type": "press", "at": null})).await;
    host.tap("host_state", "Продолжить").await;
    anna.press_when_lit().await;
    table
        .until_phase(|p| matches!(p, Phase::Answering { .. }))
        .await;
}

#[tokio::test]
async fn pack_can_be_chosen_while_people_join() {
    let mut table = Table::new(None).await;
    let _anna = table.player("Анна").await;
    let mut host = table.host().await;
    host.until("host_state", |m| m["panel"]["title"] == "Пак ещё не выбран")
        .await;
    table.session.begin(); // nothing to play yet
    table.session.load_pack(short_pack("{}"));
    let lobby = table
        .until(|s| s.pack_title.is_some() && !s.players.is_empty())
        .await;
    assert!(lobby.game.is_none());
    assert_eq!(lobby.round_count, 2);
    host.tap("host_state", "Начать игру").await;
    table.until(|s| s.game.is_some()).await;

    // The pack cannot be swapped under a running game.
    table.session.load_pack(example_pack());
    table.session.new_game();
    let lobby = table.until(|s| s.game.is_none()).await;
    assert_eq!(lobby.pack_title.as_deref(), Some("Короткий"));
}

fn clip_pack() -> Pack {
    let mut pack = short_pack("{ timers: { buzz: 1.5 } }");
    for question in &mut pack.rounds[0].themes[0].questions {
        question.text.clear();
        question.media.audio = Some("song.mp3".into());
    }
    pack
}

#[tokio::test]
async fn timer_starts_by_itself_after_the_clip() {
    let mut table = Table::new(clip_pack()).await;
    let mut anna = table.player("Анна").await;
    let mut boris = table.player("Борис").await;
    let mut host = table.host().await;
    host.tap("host_state", "Начать игру").await;
    host.tap("host_state", "Начать раунд").await;
    anna.tap("state", "100").await;
    anna.until("state", |m| {
        m["phase"]["name"] == "open" && m["phase"]["closes_at"].is_null()
    })
    .await;
    sleep(Duration::from_millis(1800)).await;
    assert!(table.state.borrow().game.as_ref().unwrap().media_playing);

    // A press during the clip counts, and the clip goes on after a wrong answer.
    anna.send(json!({"type": "press", "at": null})).await;
    host.tap("host_state", "Неверно").await;
    table
        .until(|s| s.game.as_ref().is_some_and(|g| g.media_playing))
        .await;
    table.session.media_finished();
    boris
        .until("state", |m| {
            m["phase"]["name"] == "open" && !m["phase"]["closes_at"].is_null()
        })
        .await;
    sleep(Duration::from_millis(230)).await; // the buttons light up with a short lead
    boris.send(json!({"type": "press", "at": null})).await;
    host.tap("host_state", "Верно").await;
    boris
        .until("state", |m| {
            m["panel"]["title"] == "Верно!" && m["panel"]["note"] == "+100"
        })
        .await;

    // Nobody presses the second one: the room closes it, the host only listens.
    host.tap("host_state", "Дальше").await;
    boris.tap("state", "200").await;
    table
        .until(|s| s.game.as_ref().is_some_and(|g| g.media_playing))
        .await;
    table.session.media_finished();
    table
        .until_phase(|p| matches!(p, Phase::Reveal { attempts, .. } if attempts.is_empty()))
        .await;
}

#[tokio::test]
async fn game_goes_on_when_everyone_able_to_press_is_out_during_a_clip() {
    let mut table = Table::new(clip_pack()).await;
    let mut anna = table.player("Анна").await;
    let mut boris = table.player("Борис").await;
    let mut host = table.host().await;
    host.tap("host_state", "Начать игру").await;
    host.tap("host_state", "Начать раунд").await;
    boris.send(json!({"type": "leave"})).await;
    table.until(|s| !s.players[1].connected).await;
    anna.tap("state", "100").await;
    anna.press_when_lit().await;
    host.tap("host_state", "Неверно").await;
    table
        .until_phase(|p| matches!(p, Phase::Reveal { .. }))
        .await;
}

#[tokio::test]
async fn answered_players_may_press_the_next_question() {
    let mut table = Table::new(short_pack("{}")).await;
    let mut anna = table.player("Анна").await;
    let _boris = table.player("Борис").await;
    let mut host = table.host().await;
    host.tap("host_state", "Начать игру").await;
    host.tap("host_state", "Начать раунд").await;
    anna.tap("state", "100").await;
    anna.press_when_lit().await;
    host.tap("host_state", "Неверно").await;
    host.tap("host_state", "Показать ответ").await;
    host.tap("host_state", "Дальше").await;
    anna.tap("state", "200").await;
    anna.press_when_lit().await;
    table
        .until_phase(|p| matches!(p, Phase::Answering { .. }))
        .await;
}

#[tokio::test]
async fn host_removes_a_player_and_ends_the_game_early() {
    let mut table = Table::new(short_pack("{}")).await;
    let mut ghost = table.player("Призрак").await;
    let _anna = table.player("Анна").await;
    let mut host = table.host().await;
    host.tap("host_state", "Убрать игрока").await;
    host.tap("host_state", "Призрак").await;
    ghost.until("bye", |m| m["reason"] == "removed").await;
    let lobby = table.until(|s| s.players.len() == 1).await;
    assert_eq!(lobby.players[0].name, "Анна");
    host.until("host_state", |m| {
        m["panel"]["note"] == "Игроков в комнате: 1"
    })
    .await;
    table.session.begin();
    host.tap("host_state", "Пауза").await;
    host.tap("host_state", "Закончить партию").await;
    host.tap("host_state", "Начать игру").await;
    table.until(|s| s.game.is_some()).await;
}
