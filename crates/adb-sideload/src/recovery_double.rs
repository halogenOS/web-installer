// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

//! A recovery that plays a script against the host, with its own reading of the adb wire format.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::rc::Rc;

use bulk_link::Link;

pub(crate) const VERSION_WITH_CHECKSUM: u32 = 0x0100_0000;
pub(crate) const VERSION: u32 = 0x0100_0001;
pub(crate) const DEVICE_STREAM_ID: u32 = 7;
pub(crate) const SEND_LIMIT: usize = 16 * 1024;
const HEADER_LEN: usize = 24;

/// What the recovery sends in one go: whole messages, each as the transfers that carry it.
pub(crate) type Transfers = Vec<Vec<u8>>;

pub(crate) fn message(
    command: [u8; 4],
    arg0: u32,
    arg1: u32,
    payload: &[u8],
    data_check: u32,
) -> Transfers {
    let word = u32::from_le_bytes(command);
    let length = u32::try_from(payload.len()).unwrap();
    let header = [word, arg0, arg1, length, data_check, !word]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    if payload.is_empty() {
        vec![header]
    } else {
        vec![header, payload.to_vec()]
    }
}

pub(crate) fn sum(payload: &[u8]) -> u32 {
    payload.iter().map(|&byte| u32::from(byte)).sum()
}

/// The checksum of `payload` in a message of `version`, zero where the version skips it.
fn data_check(version: u32, payload: &[u8]) -> u32 {
    if version < VERSION { sum(payload) } else { 0 }
}

pub(crate) fn connect(version: u32, max_payload: u32, banner: &[u8]) -> Transfers {
    message(
        *b"CNXN",
        version,
        max_payload,
        banner,
        data_check(version, banner),
    )
}

/// A message of the recovery on the sideload stream, sent with the ids of the stream.
#[derive(Clone, Copy)]
pub(crate) enum StreamMessage {
    Write(&'static [u8]),
    /// A WRTE whose local id is that of another stream of the recovery.
    WriteFromStream(u32, &'static [u8]),
    Okay,
    Close,
}

#[derive(Debug)]
pub(crate) struct HostMessage {
    pub(crate) command: [u8; 4],
    pub(crate) arg0: u32,
    pub(crate) arg1: u32,
}

#[derive(Default)]
pub(crate) struct Record {
    pub(crate) messages: Vec<HostMessage>,
    pub(crate) transfers: Vec<Vec<u8>>,
    /// The block number and the bytes of each block that the host sent.
    pub(crate) blocks: Vec<(u64, Vec<u8>)>,
    pub(crate) write_lens: Vec<usize>,
}

#[derive(Debug)]
pub(crate) enum DoubleFailure {
    NothingToSend,
    Broken,
}

impl Display for DoubleFailure {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NothingToSend => "the recovery has nothing left to send",
            Self::Broken => "the test broke the link",
        })
    }
}

impl Error for DoubleFailure {}

pub(crate) struct Recovery {
    /// The messages the recovery sends after the CNXN of the host.
    pub(crate) greeting: Transfers,
    /// The answer to the OPEN of the host: OKAY, or CLSE when it refuses the service.
    pub(crate) open_reply: StreamMessage,
    /// The turns of the recovery on the stream. The first goes out after the OKAY to the OPEN,
    /// each other after the host sent the block that the turn before asked for.
    pub(crate) turns: VecDeque<Vec<StreamMessage>>,
    /// The number of turns after which the link breaks.
    pub(crate) breaks_after_turns: Option<usize>,
    /// The id of the stream of the recovery, which it gives in its OKAY to the OPEN.
    pub(crate) device_stream_id: u32,
    /// Whether a receive returns a whole transfer even where it is longer than asked for.
    pub(crate) ignores_receive_limit: bool,
    pub(crate) record: Rc<RefCell<Record>>,
    turns_taken: usize,
    version: Option<u32>,
    host_stream_id: u32,
    size: u64,
    block_len: u64,
    asked: Option<(u64, usize)>,
    block_bytes: Vec<u8>,
    pending_header: Option<HostHeader>,
    outgoing: VecDeque<Vec<u8>>,
}

#[derive(Clone, Copy)]
struct HostHeader {
    command: [u8; 4],
    arg0: u32,
    arg1: u32,
    data_check: u32,
}

impl Recovery {
    pub(crate) fn new(greeting: Transfers, turns: Vec<Vec<StreamMessage>>) -> Self {
        Self {
            greeting,
            open_reply: StreamMessage::Okay,
            turns: turns.into(),
            breaks_after_turns: None,
            device_stream_id: DEVICE_STREAM_ID,
            ignores_receive_limit: false,
            record: Rc::default(),
            turns_taken: 0,
            version: None,
            host_stream_id: 0,
            size: 0,
            block_len: 0,
            asked: None,
            block_bytes: Vec::new(),
            pending_header: None,
            outgoing: VecDeque::new(),
        }
    }

    fn agreed_version(&self) -> u32 {
        self.version
            .map_or(VERSION_WITH_CHECKSUM, |version| version.min(VERSION))
    }

    fn send_on_stream(&mut self, stream_message: StreamMessage) {
        let (command, stream_id, payload): ([u8; 4], u32, &[u8]) = match stream_message {
            StreamMessage::Write(payload) => (*b"WRTE", self.device_stream_id, payload),
            StreamMessage::WriteFromStream(stream_id, payload) => (*b"WRTE", stream_id, payload),
            StreamMessage::Okay => (*b"OKAY", self.device_stream_id, &[]),
            StreamMessage::Close => (*b"CLSE", self.device_stream_id, &[]),
        };
        let data_check = data_check(self.agreed_version(), payload);
        self.outgoing.extend(message(
            command,
            stream_id,
            self.host_stream_id,
            payload,
            data_check,
        ));
    }

    fn take_turn(&mut self) {
        let Some(turn) = self.turns.pop_front() else {
            return;
        };
        self.turns_taken += 1;
        let request: Vec<u8> = turn
            .iter()
            .filter_map(|message| match message {
                StreamMessage::Write(payload) => Some(*payload),
                StreamMessage::WriteFromStream(..) | StreamMessage::Okay | StreamMessage::Close => {
                    None
                }
            })
            .flatten()
            .copied()
            .collect();
        self.asked = std::str::from_utf8(&request)
            .ok()
            .and_then(|digits| digits.parse::<u64>().ok())
            .filter(|&block| block * self.block_len < self.size)
            .map(|block| {
                let len = (self.size - block * self.block_len).min(self.block_len);
                (block, usize::try_from(len).unwrap())
            });
        for message in turn {
            self.send_on_stream(message);
        }
    }

    fn handle(&mut self, header: HostHeader, payload: &[u8]) {
        assert_eq!(
            header.data_check,
            data_check(self.agreed_version(), payload),
            "the data check of {:?}",
            header.command
        );
        match &header.command {
            b"CNXN" => {
                self.version = self
                    .greeting
                    .iter()
                    .find(|transfer| transfer.starts_with(b"CNXN"))
                    .map(|header| u32::from_le_bytes(header[4..8].try_into().unwrap()));
                self.outgoing.extend(std::mem::take(&mut self.greeting));
            }
            b"OPEN" => {
                self.host_stream_id = header.arg0;
                let service = std::str::from_utf8(payload).unwrap();
                let arguments = service
                    .strip_prefix("sideload-host:")
                    .unwrap()
                    .strip_suffix('\0')
                    .unwrap();
                let (size, block_len) = arguments.split_once(':').unwrap();
                self.size = size.parse().unwrap();
                self.block_len = block_len.parse().unwrap();
                match self.open_reply {
                    StreamMessage::Close => {
                        self.outgoing
                            .extend(message(*b"CLSE", 0, self.host_stream_id, &[], 0));
                    }
                    reply => {
                        self.send_on_stream(reply);
                        self.take_turn();
                    }
                }
            }
            b"WRTE" => {
                assert_eq!(
                    (header.arg0, header.arg1),
                    (self.host_stream_id, self.device_stream_id)
                );
                self.record.borrow_mut().write_lens.push(payload.len());
                self.block_bytes.extend(payload);
                self.send_on_stream(StreamMessage::Okay);
                let (block, len) = self
                    .asked
                    .expect("the host writes only what the recovery asked for");
                if self.block_bytes.len() == len {
                    let bytes = std::mem::take(&mut self.block_bytes);
                    self.record.borrow_mut().blocks.push((block, bytes));
                    self.take_turn();
                }
            }
            _ => {}
        }
        self.record.borrow_mut().messages.push(HostMessage {
            command: header.command,
            arg0: header.arg0,
            arg1: header.arg1,
        });
    }
}

impl Link for Recovery {
    type Error = DoubleFailure;

    const SEND_LIMIT: usize = SEND_LIMIT;

    async fn send(&mut self, bytes: &[u8]) -> Result<(), DoubleFailure> {
        assert!(bytes.len() <= SEND_LIMIT);
        if self.breaks_after_turns == Some(self.turns_taken) {
            return Err(DoubleFailure::Broken);
        }
        self.record.borrow_mut().transfers.push(bytes.to_vec());
        if let Some(header) = self.pending_header.take() {
            self.handle(header, bytes);
            return Ok(());
        }
        assert_eq!(
            bytes.len(),
            HEADER_LEN,
            "a header goes out in a transfer of its own"
        );
        let word =
            |index: usize| u32::from_le_bytes(bytes[index * 4..index * 4 + 4].try_into().unwrap());
        assert_eq!(word(5), !word(0), "the magic of the host");
        let header = HostHeader {
            command: bytes[..4].try_into().unwrap(),
            arg0: word(1),
            arg1: word(2),
            data_check: word(4),
        };
        if word(3) == 0 {
            self.handle(header, &[]);
        } else {
            self.pending_header = Some(header);
        }
        Ok(())
    }

    async fn receive(&mut self, limit: u32) -> Result<Vec<u8>, DoubleFailure> {
        let mut transfer = self
            .outgoing
            .pop_front()
            .ok_or(DoubleFailure::NothingToSend)?;
        let limit = usize::try_from(limit).unwrap();
        if transfer.len() > limit && !self.ignores_receive_limit {
            self.outgoing.push_front(transfer.split_off(limit));
        }
        Ok(transfer)
    }
}
