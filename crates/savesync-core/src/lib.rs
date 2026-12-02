//! SaveSync core: the pieces shared by the server, the CLI agent, the desktop app
//! and (through the agent) the Steam Deck plugin.
//!
//! * [`model`]: wire types of the HTTP API.
//! * [`ludusavi`]: compact index of the Ludusavi save-location manifest.
//! * `adapters`: find saves of Steam, Switch emulators, recomps, RetroArch, Wine prefixes, …
//! * `sync`: the three-way sync engine (local ↔ base ↔ server head).

pub mod convert;
pub mod i18n;
pub mod ludusavi;
pub mod model;
pub mod names;

#[cfg(feature = "client")]
pub mod adapters;
#[cfg(feature = "client")]
pub mod client;
#[cfg(feature = "client")]
pub mod config;
#[cfg(feature = "client")]
pub mod fsglob;
#[cfg(feature = "client")]
pub mod leveldb;
#[cfg(feature = "client")]
pub mod runner;
#[cfg(feature = "client")]
pub mod sync;
#[cfg(feature = "client")]
pub mod vdf;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default port of the server (S-A-V-E on a phone keypad).
pub const DEFAULT_SERVER_PORT: u16 = 7283;
/// Port of the agent's local control API (used by the Steam Deck plugin).
pub const AGENT_API_PORT: u16 = 7284;

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
