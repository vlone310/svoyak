//! Runs a whole game: connects the rules (`svoyak-core`) to the phones (`svoyak-room`).
//!
//! The app creates a room, starts a [`Session`] and draws [`SessionState`].
//! Everything the players and the host do on their devices is handled here.

mod panels;
mod session;

pub use session::{Session, SessionPlayer, SessionState};
