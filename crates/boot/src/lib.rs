//! Local unlock screen and ephemeral NetworkManager configuration for the live host.
//! No GitHub credentials or vault contents are needed here.

#[cfg(unix)]
mod command;
#[cfg(unix)]
mod console;
#[cfg(unix)]
mod network;

#[cfg(unix)]
pub use console::{load_layout as set_layout, marker, message, prompt};
#[cfg(unix)]
pub use network::network;
