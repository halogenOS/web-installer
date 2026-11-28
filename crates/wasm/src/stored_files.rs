// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::io::Write;

use byte_io::{Body, CopyError, READ_PIECE_LEN, Scratch, SourceError, visit_pieces};

use release::{PartitionName, SourceIndex};
use sha256::Sha256Digest;

use crate::firmware_source::FirmwareSource;
use crate::host_sink::HostSink;
use crate::page::Storage;
use crate::release_files_failure::ReleaseFilesError;

#[derive(Clone, Copy, Debug)]
pub(crate) enum StoredName<'a> {
    Image(&'a PartitionName),
    OwnStore(&'a PartitionName, StoreFile),
    SharedStore(StoreFile),
    SuperEmpty,
    /// The OTA package that a sideload sends to the phone.
    Package,
    StockPart {
        source: SourceIndex,
        part: usize,
        firmware: FirmwareSource<'a>,
    },
    /// The start record of a whole stored image: the listed image, with the address fetched for it.
    StartRecord(&'a StoredName<'a>),
    /// The record of the slices that a store holds, appended as each slice is finished.
    FinishedSlices(&'a StoredName<'a>),
}

impl Display for StoredName<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image(partition) => write!(f, "{partition}.img"),
            Self::OwnStore(partition, file) => write!(f, "{partition}-{}.store", file.number()),
            Self::SharedStore(file) => write!(f, "shared-files-{}.store", file.number()),
            Self::SuperEmpty => f.write_str("super_empty.img"),
            Self::Package => f.write_str("package.zip"),
            Self::StockPart {
                source,
                part,
                firmware,
            } => write!(
                f,
                "stock-{}-part-{part}.{}",
                source.0,
                firmware.stored_extension()
            ),
            Self::StartRecord(image) => write!(f, "{image}.start"),
            Self::FinishedSlices(store) => write!(f, "{store}.done"),
        }
    }
}

/// One of the two stored files of a file store. A run that places the files of a store at other
/// offsets than the earlier run writes the other stored file, so that it can copy the files that
/// it reuses from the stored file of the earlier run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreFile {
    First,
    Second,
}

impl StoreFile {
    pub(crate) const BOTH: [Self; 2] = [Self::First, Self::Second];

    fn number(self) -> u8 {
        match self {
            Self::First => 1,
            Self::Second => 2,
        }
    }
}

#[derive(Debug)]
pub(crate) struct StoredFileUnreadable {
    pub(crate) name: String,
    pub(crate) source: SourceError,
}

impl Display for StoredFileUnreadable {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Self { name, source } = self;
        write!(f, "The stored file {name} cannot be read: {source}")
    }
}

impl Error for StoredFileUnreadable {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.source)
    }
}

pub(crate) async fn create_stored_file(
    storage: &Storage,
    name: &str,
    size: u64,
) -> Result<(), ReleaseFilesError> {
    storage
        .create_file(name, size)
        .await
        .map_err(|failure| ReleaseFilesError::store_write(name, failure))
}

/// Copies the bytes of `body` to the place of `to`, handing each piece to `copied`.
/// `unreadable` names the failure to read `body`.
pub(crate) fn copy_to_stored_file(
    storage: &Storage,
    body: &dyn Body,
    to: &Destination<'_>,
    mut copied: impl FnMut(&[u8]),
    unreadable: impl FnOnce(SourceError) -> ReleaseFilesError,
) -> Result<(), ReleaseFilesError> {
    let stored = to.name.to_string();
    let mut sink = HostSink::open(storage.file_from(&stored, to.offset)?)?;
    let _copied: u64 = visit_pieces(body, &mut Scratch::new(READ_PIECE_LEN), |piece| {
        sink.write_all(piece).map_err(CopyError::Sink)?;
        copied(piece);
        Ok(())
    })
    .map_err(|error| match error {
        CopyError::Source(source) => unreadable(source),
        CopyError::Sink(source) => ReleaseFilesError::store_write(&stored, source),
    })?;
    sink.flush()
        .map_err(|source| ReleaseFilesError::store_write(&stored, source))
}

#[derive(Clone, Copy)]
pub(crate) struct Destination<'a> {
    pub(crate) name: StoredName<'a>,
    pub(crate) offset: u64,
    pub(crate) size: u64,
    pub(crate) sha256: Sha256Digest,
}
