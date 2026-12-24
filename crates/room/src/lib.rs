//! Комната «Своей игры»: телефоны игроков становятся кнопками.
//!
//! Крейт не знает правил игры. Он принимает игроков, решает, кто нажал первым,
//! и сообщает об этом событиями [`RoomEvent`]. Командует комнатой приложение
//! с табло через [`RoomHandle`].
//!
//! Ведущий заходит по отдельной ссылке. Что ему показать и какие дать кнопки,
//! решает приложение: оно передаёт [`HostPanel`], а комната возвращает событие
//! [`RoomEvent::HostAction`]. Игрокам содержимое панели не отправляется.

pub mod buzzer;
mod net;
mod protocol;
mod room;
mod server;

pub use buzzer::{BuzzerConfig, PlayerId, Press};
pub use net::{lan_addresses, qr_svg, qr_text};
pub use room::{
    ActionStyle, HostAction, HostPanel, PhaseView, PlayerView, RoomConfig, RoomEvent, RoomHandle,
    RoomSnapshot,
};
pub use server::RoomServer;
