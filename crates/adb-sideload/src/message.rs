// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt::{self, Display, Formatter};

use crate::ProtocolBreach;

// A header is `struct amessage`, six little-endian words: packages/modules/adb/types.h of
// android-17.0.0_r1, checked 2026-11-28.
const HEADER_WORDS: usize = 6;
pub(crate) const HEADER_LEN: usize = HEADER_WORDS * size_of::<u32>();

/// The command word of a message of the adb transport.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Sync,
    Cnxn,
    Auth,
    Open,
    Okay,
    Clse,
    Wrte,
    Stls,
}

impl Command {
    const ALL: [Self; 8] = [
        Self::Sync,
        Self::Cnxn,
        Self::Auth,
        Self::Open,
        Self::Okay,
        Self::Clse,
        Self::Wrte,
        Self::Stls,
    ];

    // The A_* constants in packages/modules/adb/adb.h of android-17.0.0_r1, checked 2026-11-28.
    const fn word(self) -> u32 {
        match self {
            Self::Sync => 0x434e_5953,
            Self::Cnxn => 0x4e58_4e43,
            Self::Auth => 0x4854_5541,
            Self::Open => 0x4e45_504f,
            Self::Okay => 0x5941_4b4f,
            Self::Clse => 0x4553_4c43,
            Self::Wrte => 0x4554_5257,
            Self::Stls => 0x534c_5453,
        }
    }

    fn from_word(word: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.word() == word)
    }
}

impl Display for Command {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&String::from_utf8_lossy(&self.word().to_le_bytes()))
    }
}

/// The version of the adb transport that both sides speak.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct ProtocolVersion(u32);

impl ProtocolVersion {
    // A_VERSION_MIN, A_VERSION_SKIP_CHECKSUM and A_VERSION in packages/modules/adb/adb.h of
    // android-17.0.0_r1, checked 2026-11-28. A transport starts at the lowest version.
    pub(crate) const MIN: Self = Self(0x0100_0000);
    const SKIP_CHECKSUM: Self = Self(0x0100_0001);
    pub(crate) const HOST: Self = Self(0x0100_0001);

    pub(crate) const fn word(self) -> u32 {
        self.0
    }

    /// The version both sides speak once the device announced `device_version`, as
    /// `atransport::update_version` in packages/modules/adb/transport.cpp agrees on it.
    pub(crate) fn agreed_with(device_version: u32) -> Self {
        Self(device_version).min(Self::HOST)
    }

    fn data_check(self, payload: &[u8]) -> Option<u32> {
        (self < Self::SKIP_CHECKSUM).then(|| {
            payload
                .iter()
                .map(|&byte| u32::from(byte))
                .fold(0, u32::wrapping_add)
        })
    }
}

pub(crate) struct Header {
    pub(crate) command: Command,
    pub(crate) arg0: u32,
    pub(crate) arg1: u32,
    pub(crate) data_length: u32,
    data_check: u32,
}

impl Header {
    pub(crate) fn decode(bytes: &[u8; HEADER_LEN]) -> Result<Self, ProtocolBreach> {
        let (words, _) = bytes.as_chunks::<{ size_of::<u32>() }>();
        let words: [u32; HEADER_WORDS] =
            std::array::from_fn(|index| u32::from_le_bytes(words[index]));
        let [command, arg0, arg1, data_length, data_check, magic] = words;
        if magic != !command {
            return Err(ProtocolBreach::BadMagic { command, magic });
        }
        Ok(Self {
            command: Command::from_word(command).ok_or(ProtocolBreach::UnknownCommand(command))?,
            arg0,
            arg1,
            data_length,
            data_check,
        })
    }

    /// Checks the checksum of `payload` where `version` has one.
    pub(crate) fn check_data(
        &self,
        payload: &[u8],
        version: ProtocolVersion,
    ) -> Result<(), ProtocolBreach> {
        match version.data_check(payload) {
            Some(sum) if sum != self.data_check => Err(ProtocolBreach::BadChecksum {
                command: self.command,
                data_check: self.data_check,
                sum,
            }),
            _ => Ok(()),
        }
    }

    pub(crate) fn unexpected(&self) -> ProtocolBreach {
        ProtocolBreach::Unexpected {
            command: self.command,
            arg0: self.arg0,
            arg1: self.arg1,
        }
    }
}

pub(crate) struct Message {
    pub(crate) header: Header,
    pub(crate) payload: Vec<u8>,
}

/// The header of a message that carries `payload`.
pub(crate) fn encode_header(
    command: Command,
    arg0: u32,
    arg1: u32,
    payload: &[u8],
    version: ProtocolVersion,
) -> Vec<u8> {
    let data_length =
        u32::try_from(payload.len()).expect("a payload is at most the max payload, a u32");
    [
        command.word(),
        arg0,
        arg1,
        data_length,
        version.data_check(payload).unwrap_or(0),
        !command.word(),
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect()
}
