//! A room without the big screen, to try the buzzers on real phones.

use std::{
    collections::HashMap,
    error::Error,
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};

use clap::Parser;
use svoyak_room::{
    ActionStyle, HostPanel, PanelAction, PlayerId, RoomConfig, RoomEvent, RoomHandle, RoomServer,
    lan_addresses, qr_text,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::broadcast::error::RecvError,
};

#[derive(Parser)]
#[command(about = "Комната «Своей игры» с пробными вопросами")]
struct Args {
    #[arg(long, default_value_t = 8080)]
    port: u16,
    #[arg(
        long,
        help = "Адрес для QR-кода, если выбранный сам не открывается с телефона"
    )]
    ip: Option<IpAddr>,
    #[arg(long, default_value_t = 3000, help = "Блокировка за фальстарт, мс")]
    false_start_ms: u64,
    #[arg(long, default_value_t = 10, help = "Сколько секунд даётся на нажатие")]
    press_seconds: u64,
}

const HELP: &str = "Команды (буква и Enter):
  p    список игроков
  k N  удалить игрока номер N
  q    выход";

const PRICE: i64 = 100;
const QUESTIONS: [(&str, &str); 3] = [
    (
        "Эта планета Солнечной системы вращается вокруг Солнца, лёжа на боку.",
        "Уран",
    ),
    ("Столько клеток на шахматной доске.", "64"),
    ("В этом городе стоит Медный всадник.", "Санкт-Петербург"),
];

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    let server = RoomServer::bind((Ipv4Addr::UNSPECIFIED, args.port).into()).await?;
    let mut config = RoomConfig::default();
    config.buzzer.false_start_lock = Duration::from_millis(args.false_start_ms);
    let room = server.create_room(config);

    let url = server.join_url(&room, args.ip);
    println!("{}\nИгроки: {url}", qr_text(&url).unwrap_or_default());
    println!(
        "Ведущий (не показывайте игрокам, там ответы): {}",
        server.host_url(&room, args.ip)
    );
    let others: Vec<String> = lan_addresses()
        .iter()
        .skip(1)
        .map(|ip| ip.to_string())
        .collect();
    if args.ip.is_none() && !others.is_empty() {
        println!(
            "Не открывается? Перезапустите с --ip и другим адресом: {}",
            others.join(", ")
        );
    }
    println!("\n{HELP}\n");

    let mut events = room.subscribe();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdin_open = true;
    let mut demo = Demo::new(room.clone(), Duration::from_secs(args.press_seconds));
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(event) => {
                    demo.handle(&event);
                    print_event(&room, event).await;
                }
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return Ok(()),
            },
            line = lines.next_line(), if stdin_open => {
                let Some(line) = line? else { stdin_open = false; continue };
                let mut words = line.split_whitespace();
                match (words.next(), words.next().map(str::parse)) {
                    (Some("p"), _) => print_players(&room).await,
                    (Some("k"), Some(Ok(id))) => room.remove_player(PlayerId(id)),
                    (Some("q"), _) => return Ok(()),
                    _ => println!("{HELP}"),
                }
            }
        }
    }
}

/// Stands in for the game core: three questions in a loop, a correct answer adds
/// points, a wrong one takes them away.
struct Demo {
    room: RoomHandle,
    window: Duration,
    question: usize,
    answering: Option<PlayerId>,
    scores: HashMap<PlayerId, i64>,
}

impl Demo {
    fn new(room: RoomHandle, window: Duration) -> Self {
        let demo = Self {
            room,
            window,
            question: 0,
            answering: None,
            scores: HashMap::new(),
        };
        demo.show(&[("read", "Читаю вопрос", ActionStyle::Primary)]);
        demo
    }

    fn show(&self, actions: &[(&str, &str, ActionStyle)]) {
        let (question, answer) = QUESTIONS[self.question % QUESTIONS.len()];
        self.room.set_host_panel(HostPanel {
            title: format!("Пробный вопрос за {PRICE}"),
            question: question.into(),
            answer: answer.into(),
            note: String::new(),
            actions: actions
                .iter()
                .map(|&(id, label, style)| PanelAction::new(id, label, style))
                .collect(),
            ..HostPanel::default()
        });
    }

    fn handle(&mut self, event: &RoomEvent) {
        match event {
            RoomEvent::HostAction { id, .. } => match id.as_str() {
                "read" => {
                    self.room.start_reading();
                    self.show(&[("open", "Зажечь кнопки", ActionStyle::Primary)]);
                }
                "open" => self.room.open(Some(self.window)),
                "correct" => {
                    self.change_score(PRICE);
                    self.next_question();
                }
                "wrong" => {
                    self.change_score(-PRICE);
                    self.room.reject_answer(Some(self.window));
                }
                _ => self.next_question(),
            },
            RoomEvent::Opening { .. } => self.show(&[("skip", "Снять вопрос", ActionStyle::Plain)]),
            RoomEvent::Answering { player, .. } => {
                self.answering = Some(*player);
                self.show(&[
                    ("correct", "Верно", ActionStyle::Correct),
                    ("wrong", "Неверно", ActionStyle::Wrong),
                ]);
            }
            RoomEvent::NobodyPressed => self.show(&[("next", "Дальше", ActionStyle::Primary)]),
            RoomEvent::PlayerLeft { player } if self.answering == Some(*player) => {
                self.next_question()
            }
            _ => {}
        }
    }

    fn change_score(&mut self, delta: i64) {
        let Some(player) = self.answering.take() else {
            return;
        };
        let score = self.scores.entry(player).or_default();
        *score += delta;
        self.room.set_score(player, *score);
    }

    fn next_question(&mut self) {
        self.answering = None;
        self.question += 1;
        self.room.close();
        self.show(&[("read", "Читаю вопрос", ActionStyle::Primary)]);
    }
}

async fn name(room: &RoomHandle, id: PlayerId) -> String {
    let players = room.snapshot().await.map(|s| s.players).unwrap_or_default();
    players
        .into_iter()
        .find(|p| p.id == id)
        .map_or_else(|| format!("№{}", id.0), |p| p.name)
}

async fn print_players(room: &RoomHandle) {
    for p in room.snapshot().await.map(|s| s.players).unwrap_or_default() {
        println!(
            "  {}  {}{}",
            p.id.0,
            p.name,
            if p.connected {
                ""
            } else {
                " (нет связи)"
            }
        );
    }
}

async fn print_event(room: &RoomHandle, event: RoomEvent) {
    match event {
        RoomEvent::HostConnected => println!("Ведущий на связи"),
        RoomEvent::HostDisconnected => println!("Нет связи с ведущим"),
        RoomEvent::HostAction { .. }
        | RoomEvent::PlayerAction { .. }
        | RoomEvent::PlayerDraft { .. }
        | RoomEvent::LatePress { .. } => {}
        RoomEvent::PlayerJoined { name, .. } => println!("Вошёл игрок {name}"),
        RoomEvent::PlayerDisconnected { player } => {
            println!("Нет связи: {}", name(room, player).await)
        }
        RoomEvent::PlayerReconnected { player } => {
            println!("Снова на связи: {}", name(room, player).await)
        }
        RoomEvent::PlayerLeft { player } => println!("Игрок №{} вышел", player.0),
        RoomEvent::Opening { .. } => println!("Кнопки горят"),
        RoomEvent::FalseStart { player } => println!("Фальстарт: {}", name(room, player).await),
        RoomEvent::NobodyPressed => println!("Никто не нажал"),
        RoomEvent::Answering { presses, .. } => {
            for (i, press) in presses.iter().enumerate() {
                let who = name(room, press.player).await;
                let mark = if i == 0 {
                    "Отвечает"
                } else {
                    "   затем"
                };
                println!(
                    "{mark}: {who}, {:.0} мс",
                    press.reaction.as_secs_f64() * 1000.0
                );
            }
        }
    }
}
