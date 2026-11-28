// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;
use std::num::{NonZeroU32, NonZeroU64};

use bulk_link::Link;
use byte_io::{ByteSource, clamp_len, to_len, u64_from_u32, usize_from_u32};

use crate::connection::Connection;
use crate::message::Message;
use crate::{Command, ProtocolBreach, SideloadError};

// SIDELOAD_HOST_BLOCK_SIZE, which is CHUNK_SIZE: packages/modules/adb/client/commandline.cpp and
// packages/modules/adb/adb.h of android-17.0.0_r1, checked 2026-11-28.
const BLOCK_LEN: u32 = 64 * 1024;

// The recovery asks for a block by its number in eight decimal digits
// (`FuseAdbDataProvider::ReadBlockAlignedData` in bootable/recovery/minadbd/fuse_adb_provider.cpp)
// and ends with kMinadbdServicesExitSuccess or kMinadbdServicesExitFailure
// (packages/modules/adb/services.h), both of android-17.0.0_r1, checked 2026-11-28.
const REQUEST_LEN: usize = 8;
const DONE: &[u8] = b"DONEDONE";
const FAILED: &[u8] = b"FAILFAIL";

// The first id of a local socket of the AOSP host: local_socket_next_id in
// packages/modules/adb/sockets.cpp of android-17.0.0_r1, checked 2026-11-28.
const HOST_STREAM_ID: u32 = 1;

/// How the device ended the sideload. A recovery in its sideload mode ends with
/// [`SideloadEnd::Done`] whether the install succeeded or not
/// (`RunAdbFuseSideload` in `bootable/recovery/minadbd/minadbd_services.cpp` of android-17.0.0_r1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SideloadEnd {
    Done,
    Failed,
}

/// The progress of a sideload. The recovery reads blocks again while it verifies and installs
/// the zip, so `sent` counts each block once and reaches `size` when every block went out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SideloadProgress {
    pub sent: u64,
    pub size: u64,
}

impl SideloadProgress {
    #[must_use]
    pub fn every_block_sent(self) -> bool {
        self.sent == self.size
    }
}

/// How the device ended the sideload, and whether the host's OKAY to the end and its CLSE of the
/// stream went out after it. The device decided `end` before, so a failure of `closing` leaves it
/// standing.
#[derive(Debug)]
pub struct SideloadOutcome<E> {
    pub end: SideloadEnd,
    pub closing: Result<(), E>,
}

/// Sends `zip` over `link` to a recovery in its sideload mode, as `adb sideload` does, and returns
/// how the recovery ended the sideload.
///
/// # Errors
///
/// Returns a [`SideloadError`] when the zip is empty or cannot be read, the link fails, the device
/// is not a recovery in its sideload mode, it refuses the sideload or it breaks the protocol.
pub async fn sideload<L: Link>(
    link: L,
    zip: &dyn ByteSource,
    on_progress: &mut dyn FnMut(SideloadProgress),
) -> Result<SideloadOutcome<L::Error>, SideloadError<L::Error>> {
    let size = NonZeroU64::new(zip.len()).ok_or(SideloadError::EmptyZip)?;
    let mut stream = SideloadStream::open(Connection::open(link).await?, size).await?;
    let mut buffer = vec![0; clamp_len(size.get(), usize_from_u32(BLOCK_LEN))];
    let mut sent_blocks = HashSet::new();
    let mut sent = 0;
    loop {
        let block = match stream.read_request().await? {
            Request::Block(block) => block,
            Request::End(end) => {
                return Ok(SideloadOutcome {
                    end,
                    closing: stream.close().await,
                });
            }
        };
        stream.acknowledge().await?;
        let bytes = read_block(zip, block, &mut buffer)?;
        stream.write(bytes).await?;
        if sent_blocks.insert(block) {
            sent += to_len(bytes.len());
            on_progress(SideloadProgress {
                sent,
                size: size.get(),
            });
        }
    }
}

fn read_block<'a, E>(
    zip: &dyn ByteSource,
    block: u64,
    buffer: &'a mut [u8],
) -> Result<&'a [u8], SideloadError<E>> {
    let size = zip.len();
    let offset = block
        .checked_mul(u64_from_u32(BLOCK_LEN))
        .filter(|&offset| offset < size)
        .ok_or(ProtocolBreach::BlockPastEnd { block, size })?;
    let bytes = &mut buffer[..clamp_len(size - offset, usize_from_u32(BLOCK_LEN))];
    zip.read_at(offset, bytes).map_err(SideloadError::Read)?;
    Ok(bytes)
}

enum Request {
    Block(u64),
    End(SideloadEnd),
}

impl Request {
    fn parse(request: Vec<u8>) -> Result<Self, ProtocolBreach> {
        match request.as_slice() {
            DONE => Ok(Self::End(SideloadEnd::Done)),
            FAILED => Ok(Self::End(SideloadEnd::Failed)),
            digits if digits.len() == REQUEST_LEN && digits.iter().all(u8::is_ascii_digit) => {
                Ok(Self::Block(digits.iter().fold(0, |number, digit| {
                    number * 10 + u64::from(digit - b'0')
                })))
            }
            _ => Err(ProtocolBreach::BadRequest(request)),
        }
    }
}

/// The sideload-host service of the device, opened as a stream of the transport.
struct SideloadStream<L> {
    connection: Connection<L>,
    device_id: NonZeroU32,
}

impl<L: Link> SideloadStream<L> {
    async fn open(
        mut connection: Connection<L>,
        size: NonZeroU64,
    ) -> Result<Self, SideloadError<L::Error>> {
        // `adb_sideload_install` in packages/modules/adb/client/commandline.cpp names the service,
        // and `connect_to_remote` in packages/modules/adb/sockets.cpp ends it with a NUL byte, both
        // of android-17.0.0_r1, checked 2026-11-28.
        let service = format!("sideload-host:{size}:{BLOCK_LEN}\0");
        connection
            .send(Command::Open, HOST_STREAM_ID, 0, service.as_bytes())
            .await
            .map_err(SideloadError::Link)?;
        let reply = connection.receive().await?.header;
        match (reply.command, NonZeroU32::new(reply.arg0)) {
            (Command::Okay, Some(device_id)) if reply.arg1 == HOST_STREAM_ID => Ok(Self {
                connection,
                device_id,
            }),
            (Command::Clse, _) if reply.arg1 == HOST_STREAM_ID => {
                Err(SideloadError::ServiceRefused)
            }
            _ => Err(reply.unexpected().into()),
        }
    }

    /// Reads the next request. The recovery writes one and waits for the answer, so more bytes
    /// than a request are a breach. The last WRTE of the request waits for the OKAY of
    /// [`Self::acknowledge`] or [`Self::close`].
    async fn read_request(&mut self) -> Result<Request, SideloadError<L::Error>> {
        let mut request = self.receive_on_stream(Command::Wrte).await?;
        while request.len() < REQUEST_LEN {
            self.acknowledge().await?;
            request.extend(self.receive_on_stream(Command::Wrte).await?);
        }
        Ok(Request::parse(request)?)
    }

    async fn acknowledge(&mut self) -> Result<(), SideloadError<L::Error>> {
        self.send(Command::Okay, &[])
            .await
            .map_err(SideloadError::Link)
    }

    /// Writes `bytes` in messages the device takes, each after the device took the one before.
    async fn write(&mut self, bytes: &[u8]) -> Result<(), SideloadError<L::Error>> {
        for payload in bytes.chunks(self.connection.payload_limit()) {
            self.send(Command::Wrte, payload)
                .await
                .map_err(SideloadError::Link)?;
            let _payload_of_okay = self.receive_on_stream(Command::Okay).await?;
        }
        Ok(())
    }

    /// Acknowledges the end that the device wrote and closes the stream.
    async fn close(&mut self) -> Result<(), L::Error> {
        self.send(Command::Okay, &[]).await?;
        self.send(Command::Clse, &[]).await
    }

    /// Receives the next message, which has to be `expected` on this stream, and returns its
    /// payload.
    async fn receive_on_stream(
        &mut self,
        expected: Command,
    ) -> Result<Vec<u8>, SideloadError<L::Error>> {
        let Message { header, payload } = self.connection.receive().await?;
        let on_stream = header.arg0 == self.device_id.get() && header.arg1 == HOST_STREAM_ID;
        match header.command {
            command if on_stream && command == expected => Ok(payload),
            Command::Clse if on_stream => Err(ProtocolBreach::StreamClosed.into()),
            _ => Err(header.unexpected().into()),
        }
    }

    async fn send(&mut self, command: Command, payload: &[u8]) -> Result<(), L::Error> {
        self.connection
            .send(command, HOST_STREAM_ID, self.device_id.get(), payload)
            .await
    }
}

#[cfg(test)]
mod tests;
