//! Игровое ядро «Своей игры»: правила и формат паков, без интерфейса и сети.
//!
//! Пак загружается через [`Pack::load`] или [`Pack::from_yaml`], партия создаётся
//! через [`Game::new`]. Дальше ядру передают команды игроков ([`Game::player`]),
//! команды ведущего ([`Game::host`]) и прошедшее время ([`Game::advance`]).
//! Каждый вызов возвращает список событий, а [`Game::state`] отдаёт полное
//! состояние, которое можно показывать всем. Правильный ответ и тайные ставки
//! есть только в [`Game::host_state`].

mod command;
mod game;
mod judge;
mod pack;
mod rules;
mod state;

pub use command::{Bid, CommandError, Event, HostCommand, PlayerCommand};
pub use game::Game;
pub use judge::{HostJudge, Judge, Ruling};
pub use pack::{Final, Media, Pack, PackError, Problem, Question, QuestionType, Round, Theme};
pub use rules::{RoundStarter, Rules, Timers};
pub use state::*;
