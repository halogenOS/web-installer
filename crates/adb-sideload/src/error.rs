// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt::{self, Display, Formatter};

use byte_io::SourceError;

use crate::{Command, DeviceState};

/// Why a sideload stopped before the device ended it.
#[derive(Debug)]
pub enum SideloadError<E> {
    EmptyZip,
    Link(E),
    /// A receive of the link returned no bytes or more than `limit`.
    LinkContract {
        limit: u32,
        received: usize,
    },
    Read(SourceError),
    /// The device asks the host to authorize itself, as a phone running its system with USB
    /// debugging does. A recovery in its sideload mode never asks.
    AuthorizationRequested,
    NotInSideload(DeviceState),
    UnknownDeviceState(String),
    ServiceRefused,
    Protocol(ProtocolBreach),
}

/// A message of the device that breaks the adb protocol or the sideload stream.
#[derive(Debug)]
pub enum ProtocolBreach {
    BadMagic {
        command: u32,
        magic: u32,
    },
    UnknownCommand(u32),
    BadChecksum {
        command: Command,
        data_check: u32,
        sum: u32,
    },
    PayloadTooLong {
        command: Command,
        data_length: u32,
        max_payload: u32,
    },
    NoMaxPayload,
    Unexpected {
        command: Command,
        arg0: u32,
        arg1: u32,
    },
    BadRequest(Vec<u8>),
    BlockPastEnd {
        block: u64,
        size: u64,
    },
    StreamClosed,
}

impl<E> From<ProtocolBreach> for SideloadError<E> {
    fn from(breach: ProtocolBreach) -> Self {
        Self::Protocol(breach)
    }
}

impl<E: Display> Display for SideloadError<E> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyZip => f.write_str("the zip is empty"),
            Self::Link(source) => write!(f, "the connection to the phone failed: {source}"),
            Self::LinkContract { limit, received } => write!(
                f,
                "the link received {received} bytes, outside the range of 1 to {limit}"
            ),
            Self::Read(source) => write!(f, "the zip cannot be read: {source}"),
            Self::AuthorizationRequested => {
                f.write_str("the phone asks to authorize this computer for USB debugging")
            }
            Self::NotInSideload(state) => {
                write!(f, "the phone is in the {state} state, not in sideload")
            }
            Self::UnknownDeviceState(state) => {
                write!(
                    f,
                    "the phone is in the unknown state {state:?}, not in sideload"
                )
            }
            Self::ServiceRefused => f.write_str("the phone refused the sideload"),
            Self::Protocol(breach) => write!(f, "the phone broke the adb protocol: {breach}"),
        }
    }
}

impl<E: Error + 'static> Error for SideloadError<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Link(source) => Some(source),
            Self::Read(source) => Some(source),
            Self::Protocol(breach) => Some(breach),
            Self::EmptyZip
            | Self::LinkContract { .. }
            | Self::AuthorizationRequested
            | Self::NotInSideload(_)
            | Self::UnknownDeviceState(_)
            | Self::ServiceRefused => None,
        }
    }
}

impl Display for ProtocolBreach {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic { command, magic } => write!(
                f,
                "a message with the command word {command:#010x} has the magic {magic:#010x}"
            ),
            Self::UnknownCommand(command) => {
                write!(f, "a message has the unknown command word {command:#010x}")
            }
            Self::BadChecksum {
                command,
                data_check,
                sum,
            } => write!(
                f,
                "a {command} message has the checksum {data_check:#010x}, its payload sums to \
                 {sum:#010x}"
            ),
            Self::PayloadTooLong {
                command,
                data_length,
                max_payload,
            } => write!(
                f,
                "a {command} message carries {data_length} bytes, more than the max payload of \
                 {max_payload}"
            ),
            Self::NoMaxPayload => f.write_str("the phone takes messages without a payload only"),
            Self::Unexpected {
                command,
                arg0,
                arg1,
            } => write!(f, "the message {command}({arg0}, {arg1}) came out of order"),
            Self::BadRequest(request) => write!(
                f,
                "the request {:?} is neither a block number nor an end",
                String::from_utf8_lossy(request)
            ),
            Self::BlockPastEnd { block, size } => {
                write!(
                    f,
                    "block {block} starts past the end of the {size} bytes of the zip"
                )
            }
            Self::StreamClosed => f.write_str("the phone closed the sideload before it ended it"),
        }
    }
}

impl Error for ProtocolBreach {}
