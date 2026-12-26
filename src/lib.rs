//! Shared by the desktop player and standalone Cargo examples.
pub mod i18n;
pub mod loading;
pub mod profile;
pub mod transport;
pub mod writer;
pub mod network;
#[cfg_attr(not(windows), path = "secrets_linux.rs")]
pub mod secrets;
