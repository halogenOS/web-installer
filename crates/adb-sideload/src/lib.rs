// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

//! The host side of `adb sideload`, which sends an installable zip to a recovery that waits in
//! its sideload mode.

#![forbid(unsafe_code)]

mod connection;
mod error;
mod message;
#[cfg(test)]
mod recovery_double;
mod sideload;

pub use connection::{DeviceState, UnknownDeviceState};
pub use error::{ProtocolBreach, SideloadError};
pub use message::Command;
pub use sideload::{SideloadEnd, SideloadOutcome, SideloadProgress, sideload};
