// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt::{self, Display, Formatter};

use byte_io::SourceError;

use release::{PartitionName, SourceIndex};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use tsify::Tsify;

use crate::firmware_source::FirmwareSource;
use crate::page::Storage;
use crate::release_files_failure::ReleaseFilesError;

#[derive(Clone, Copy, Debug)]
pub(crate) enum StoredName<'a> {
    Image(&'a PartitionName),
    OwnStore(&'a PartitionName),
    SharedStore,
    SuperEmpty,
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
            Self::OwnStore(partition) => write!(f, "{partition}.store"),
            Self::SharedStore => f.write_str("shared-files.store"),
            Self::SuperEmpty => f.write_str("super_empty.img"),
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

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, Tsify)]
pub(crate) enum StockFileStore {
    Own(PartitionName),
    Shared,
}

impl StockFileStore {
    pub(crate) fn stored_name(&self) -> StoredName<'_> {
        match self {
            Self::Own(partition) => StoredName::OwnStore(partition),
            Self::Shared => StoredName::SharedStore,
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

#[derive(Clone, Copy)]
pub(crate) struct Destination<'a> {
    pub(crate) name: StoredName<'a>,
    pub(crate) offset: u64,
    pub(crate) size: u64,
    pub(crate) sha256: Sha256Digest,
}
