//! The room for «Своя игра»: players' phones become buzzers.
//!
//! The crate knows nothing about the rules. It lets players in, decides who pressed
//! first and reports it as [`RoomEvent`]s. The app with the big screen controls
//! the room through [`RoomHandle`].
//!
//! The host joins by a separate link. The app decides what the host sees and which
//! buttons are there: it passes a [`HostPanel`], and the room answers with
//! [`RoomEvent::HostAction`]. The panel's content is never sent to players.
//! In the same way the app can show a player a [`PlayerPanel`] instead of the buzzer.

pub mod buzzer;
mod net;
mod panel;
mod protocol;
mod room;
mod server;

pub use buzzer::{BuzzerConfig, PlayerId, Press};
pub use net::{lan_addresses, qr_svg, qr_text};
pub use panel::{
    ActionStyle, HostPanel, InputKind, PanelAction, PanelInput, PanelSection, PlayerPanel,
};
pub use room::{PhaseView, PlayerView, RoomConfig, RoomEvent, RoomHandle, RoomSnapshot};
pub use server::RoomServer;
