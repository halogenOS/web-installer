// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::num::NonZeroU32;
use std::str::FromStr;

use bulk_link::Link;
use byte_io::usize_from_u32;

use crate::message::{HEADER_LEN, Header, Message, ProtocolVersion, encode_header};
use crate::{Command, ProtocolBreach, SideloadError};

// MAX_PAYLOAD in packages/modules/adb/adb.h of android-17.0.0_r1, checked 2026-11-28.
const MAX_PAYLOAD: NonZeroU32 = NonZeroU32::new(1024 * 1024).expect("1 MiB is not zero");

// The banner of the AOSP host without its features (`get_connection_string` in
// packages/modules/adb/adb.cpp of android-17.0.0_r1, checked 2026-11-28). The sideload needs none
// of them.
const HOST_BANNER: &[u8] = b"host::";

/// The state that a device names first in its banner, as `parse_banner` in
/// packages/modules/adb/adb.cpp of android-17.0.0_r1 reads it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceState {
    Bootloader,
    Device,
    Host,
    Recovery,
    Rescue,
    Sideload,
}

impl DeviceState {
    const ALL: [Self; 6] = [
        Self::Bootloader,
        Self::Device,
        Self::Host,
        Self::Recovery,
        Self::Rescue,
        Self::Sideload,
    ];

    const fn banner_word(self) -> &'static str {
        match self {
            Self::Bootloader => "bootloader",
            Self::Device => "device",
            Self::Host => "host",
            Self::Recovery => "recovery",
            Self::Rescue => "rescue",
            Self::Sideload => "sideload",
        }
    }
}

/// A banner word that names no state of the adb transport.
#[derive(Debug)]
pub struct UnknownDeviceState;

impl Display for UnknownDeviceState {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("the banner names no state of the adb transport")
    }
}

impl Error for UnknownDeviceState {}

impl FromStr for DeviceState {
    type Err = UnknownDeviceState;

    fn from_str(text: &str) -> Result<Self, UnknownDeviceState> {
        Self::ALL
            .into_iter()
            .find(|state| state.banner_word() == text)
            .ok_or(UnknownDeviceState)
    }
}

impl Display for DeviceState {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(self.banner_word())
    }
}

/// The adb transport over a link to a device in its sideload mode.
pub(crate) struct Connection<L> {
    link: L,
    version: ProtocolVersion,
    max_payload: NonZeroU32,
}

impl<L: Link> Connection<L> {
    /// Exchanges CNXN messages with the device and checks that it waits for a sideload.
    pub(crate) async fn open(link: L) -> Result<Self, SideloadError<L::Error>> {
        const { assert!(L::SEND_LIMIT >= HEADER_LEN, "a header goes out in one send") };
        let mut connection = Self {
            link,
            version: ProtocolVersion::MIN,
            max_payload: MAX_PAYLOAD,
        };
        connection
            .send(
                Command::Cnxn,
                ProtocolVersion::HOST.word(),
                MAX_PAYLOAD.get(),
                HOST_BANNER,
            )
            .await
            .map_err(SideloadError::Link)?;
        let Message { header, payload } = loop {
            let message = connection.read_message().await?;
            match message.header.command {
                Command::Cnxn => break message,
                Command::Auth => return Err(SideloadError::AuthorizationRequested),
                // docs/dev/protocol.md in packages/modules/adb of android-17.0.0_r1, checked
                // 2026-11-28: "Any messages received before a CONNECT message MUST be ignored."
                _ => {}
            }
        };
        connection.version = ProtocolVersion::agreed_with(header.arg0);
        connection.max_payload = NonZeroU32::new(header.arg1.min(MAX_PAYLOAD.get()))
            .ok_or(ProtocolBreach::NoMaxPayload)?;
        header.check_data(&payload, connection.version)?;
        match banner_state(&payload)? {
            DeviceState::Sideload => Ok(connection),
            state => Err(SideloadError::NotInSideload(state)),
        }
    }

    /// The most bytes that one message of the host carries.
    pub(crate) fn payload_limit(&self) -> usize {
        usize_from_u32(self.max_payload.get()).min(L::SEND_LIMIT)
    }

    /// Sends the header and the payload of a message, each in one transfer, as
    /// `UsbConnection::Write` in `packages/modules/adb/client/transport_usb.cpp` of
    /// android-17.0.0_r1 does.
    pub(crate) async fn send(
        &mut self,
        command: Command,
        arg0: u32,
        arg1: u32,
        payload: &[u8],
    ) -> Result<(), L::Error> {
        let header = encode_header(command, arg0, arg1, payload, self.version);
        self.link.send(&header).await?;
        if !payload.is_empty() {
            self.link.send(payload).await?;
        }
        Ok(())
    }

    pub(crate) async fn receive(&mut self) -> Result<Message, SideloadError<L::Error>> {
        let message = self.read_message().await?;
        message.header.check_data(&message.payload, self.version)?;
        Ok(message)
    }

    async fn read_message(&mut self) -> Result<Message, SideloadError<L::Error>> {
        let mut header = [0; HEADER_LEN];
        self.receive_into(&mut header).await?;
        let header = Header::decode(&header)?;
        if header.data_length > self.max_payload.get() {
            return Err(ProtocolBreach::PayloadTooLong {
                command: header.command,
                data_length: header.data_length,
                max_payload: self.max_payload.get(),
            }
            .into());
        }
        let mut payload = vec![0; usize_from_u32(header.data_length)];
        self.receive_into(&mut payload).await?;
        Ok(Message { header, payload })
    }

    /// Fills `buffer` from one or more transfers.
    async fn receive_into(&mut self, buffer: &mut [u8]) -> Result<(), SideloadError<L::Error>> {
        let mut unfilled = buffer;
        while !unfilled.is_empty() {
            let limit = u32::try_from(unfilled.len()).unwrap_or(u32::MAX);
            let piece = self
                .link
                .receive(limit)
                .await
                .map_err(SideloadError::Link)?;
            let (filled, rest) = Some(piece.len())
                .filter(|&received| received > 0)
                .and_then(|received| unfilled.split_at_mut_checked(received))
                .ok_or(SideloadError::LinkContract {
                    limit,
                    received: piece.len(),
                })?;
            filled.copy_from_slice(&piece);
            unfilled = rest;
        }
        Ok(())
    }
}

fn banner_state<E>(banner: &[u8]) -> Result<DeviceState, SideloadError<E>> {
    let word_len = banner
        .iter()
        .position(|&byte| byte == b':')
        .unwrap_or(banner.len());
    let word = String::from_utf8_lossy(&banner[..word_len]);
    word.parse()
        .map_err(|UnknownDeviceState| SideloadError::UnknownDeviceState(word.into_owned()))
}
