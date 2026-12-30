//! A whole game without the big screen: the pack is played from phones,
//! the terminal shows what the big screen would.

use std::{error::Error, net::Ipv4Addr};

use svoyak_core::{Pack, Phase};
use svoyak_room::{RoomConfig, RoomServer, qr_text};
use svoyak_session::Session;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let pack = Pack::load(args.next().unwrap_or_else(|| "packs/example".into()))?;
    let ip = args.next().map(|ip| ip.parse()).transpose()?;

    let server = RoomServer::bind((Ipv4Addr::UNSPECIFIED, 8080).into()).await?;
    let room = server.create_room(RoomConfig::default());
    let session = Session::start(&server, room, Some(pack), ip);
    let mut state = session.state();
    let url = state.borrow().join_url.clone();
    println!("{}\nИгроки: {url}", qr_text(&url).unwrap_or_default());
    println!(
        "Ведущий (не показывайте игрокам, там ответы): {}\n",
        session.host_url()
    );

    let mut last = String::new();
    while state.changed().await.is_ok() {
        let current = state.borrow_and_update();
        let text = match &current.game {
            None => {
                let names: Vec<_> = current.players.iter().map(|p| p.name.as_str()).collect();
                format!("В комнате: {}", names.join(", "))
            }
            Some(game) => {
                if game.media_playing {
                    // The terminal cannot play clips.
                    session.media_finished();
                }
                let scores: Vec<_> = game
                    .players
                    .iter()
                    .map(|p| format!("{} {}", p.name, p.score))
                    .collect();
                let now = match &game.phase {
                    Phase::Reading { question }
                    | Phase::Buzzing { question, .. }
                    | Phase::Answering { question, .. }
                    | Phase::FinalAnswers { question, .. } => format!("Вопрос: {}", question.text),
                    Phase::Reveal { answer, .. } => format!("Ответ: {answer}"),
                    Phase::GameOver { .. } => "Игра окончена".into(),
                    _ => game.round.name.clone(),
                };
                format!("{now} | {}", scores.join(", "))
            }
        };
        if text != last {
            println!("{text}");
            last = text;
        }
    }
    Ok(())
}
