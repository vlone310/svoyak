//! Core of the «Своя игра» quiz: rules and pack format, with no UI or networking.
//!
//! A pack is loaded with [`Pack::load`] or [`Pack::from_yaml`], a game is created
//! with [`Game::new`]. After that the core receives player commands ([`Game::player`]),
//! host commands ([`Game::host`]) and elapsed time ([`Game::advance`]).
//! Each call returns a list of events, and [`Game::state`] gives the full state,
//! which is safe to show to everyone. The right answer and secret bets
//! are only available in [`Game::host_state`].

mod command;
mod game;
mod judge;
mod pack;
mod rules;
mod state;

pub use command::{Bid, CommandError, Event, HostCommand, PlayerCommand};
pub use game::Game;
pub use judge::{HostJudge, Judge, Ruling};
pub use pack::{
    FORMAT, Final, Location, Media, Pack, PackError, Problem, Question, QuestionType, Round,
    Section, Theme,
};
pub use rules::{RoundStarter, Rules, Timers};
pub use state::*;
