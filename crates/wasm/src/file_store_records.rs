// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::iter;
use std::rc::Rc;

use release::{BuiltImageStores, FileStore, Origin, StoredFile};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;

use crate::file_fetches::Fetch;
use crate::kept_stores::{KeptStores, StoreRecord};
use crate::page::Storage;
use crate::release_files_failure::ReleaseFilesError;
use crate::remote_file::RemoteFile;
use crate::stored_files::{Destination, StoredName};

/// The length that a run plans for a file store, which names the content of its record.
#[derive(Deserialize, PartialEq, Serialize)]
struct PlannedStore {
    len: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) struct CheckedFile {
    offset: u64,
    size: u64,
    sha256: Sha256Digest,
}

impl CheckedFile {
    pub(crate) fn of(to: &Destination<'_>) -> Self {
        Self {
            offset: to.offset,
            size: to.size,
            sha256: to.sha256,
        }
    }

    fn of_stored(file: &StoredFile<'_>) -> Self {
        Self {
            offset: file.offset,
            size: file.size,
            sha256: file.sha256,
        }
    }
}

/// The records of the shared store and of the own store of each image of `stores.images`, in
/// that order.
pub(crate) struct FileStoreRecords {
    pub(crate) shared: FileStoreRecord,
    pub(crate) images: Vec<FileStoreRecord>,
}

/// The files that a file store holds from an earlier run, and the record of those that this run
/// adds.
pub(crate) struct FileStoreRecord {
    held: BTreeSet<CheckedFile>,
    record: Rc<StoreRecord<CheckedFile>>,
}

/// The names of the file stores of `stores`, the shared one first.
pub(crate) fn file_store_names<'r>(
    stores: &BuiltImageStores<'r>,
) -> impl Iterator<Item = StoredName<'r>> {
    iter::once(StoredName::SharedStore).chain(
        stores
            .images
            .iter()
            .map(|files| StoredName::OwnStore(files.partition)),
    )
}

impl FileStoreRecords {
    pub(crate) async fn start(
        storage: &Storage,
        kept: &KeptStores,
        stores: &BuiltImageStores<'_>,
    ) -> Result<Self, ReleaseFilesError> {
        let shared =
            FileStoreRecord::start(storage, kept, StoredName::SharedStore, &stores.shared).await?;
        let mut images = Vec::new();
        for files in &stores.images {
            let own = StoredName::OwnStore(files.partition);
            images.push(FileStoreRecord::start(storage, kept, own, &files.unshared).await?);
        }
        Ok(Self { shared, images })
    }
}

impl FileStoreRecord {
    async fn start(
        storage: &Storage,
        kept: &KeptStores,
        store: StoredName<'_>,
        planned: &FileStore<'_>,
    ) -> Result<Self, ReleaseFilesError> {
        let len = planned.len();
        let recorded = kept.record_of(storage, store, PlannedStore { len });
        let held = held_files(
            recorded.recorded_slices(),
            recorded.stored_len() == Some(len),
            &downloaded_files(planned),
        );
        let record = recorded
            .restart(storage, &held.iter().copied().collect::<Vec<_>>())
            .await?;
        Ok(Self {
            held,
            record: Rc::new(record),
        })
    }

    /// The fetch of `file` into `to`, unless the store holds the file from an earlier run.
    pub(crate) fn fetch_unless_held<'a>(
        &self,
        file: RemoteFile,
        to: Destination<'a>,
    ) -> Option<Fetch<'a>> {
        (!self.held.contains(&CheckedFile::of(&to)))
            .then(|| Fetch::in_store(file, to, Rc::clone(&self.record)))
    }

    pub(crate) fn record(&self) -> Rc<StoreRecord<CheckedFile>> {
        Rc::clone(&self.record)
    }
}

/// The files of `planned` that a run downloads into the store, unlike the stock files that it
/// reads from the stock firmware.
fn downloaded_files(planned: &FileStore<'_>) -> BTreeSet<CheckedFile> {
    planned
        .files()
        .filter(|file| !matches!(file.origin, Origin::Stock { .. }))
        .map(CheckedFile::of_stored)
        .collect()
}

/// The files of `downloaded` that a kept store holds: those that its record lists, when the store
/// has the planned length. A store of another length was resized, or is gone.
fn held_files(
    recorded: &[CheckedFile],
    has_planned_len: bool,
    downloaded: &BTreeSet<CheckedFile>,
) -> BTreeSet<CheckedFile> {
    recorded
        .iter()
        .filter(|&file| has_planned_len && downloaded.contains(file))
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record_doubles::RecordInMemory;

    fn checked(offset: u64) -> CheckedFile {
        CheckedFile {
            offset,
            size: 100,
            sha256: Sha256Digest::of(&offset.to_le_bytes()),
        }
    }

    fn destination(file: CheckedFile) -> Destination<'static> {
        Destination {
            name: StoredName::SharedStore,
            offset: file.offset,
            size: file.size,
            sha256: file.sha256,
        }
    }

    fn remote(offset: u64) -> RemoteFile {
        RemoteFile::Asset {
            release: "1".to_owned(),
            name: format!("delta-{offset}"),
            address: format!("https://release.example/delta-{offset}"),
        }
    }

    #[test]
    fn a_store_of_the_planned_length_holds_the_recorded_files_that_the_run_downloads() {
        let downloaded = BTreeSet::from([checked(0), checked(200)]);
        assert_eq!(
            held_files(&[checked(0), checked(100), checked(200)], true, &downloaded),
            downloaded
        );
    }

    #[test]
    fn a_store_of_another_length_or_one_that_is_gone_holds_no_file() {
        let downloaded = BTreeSet::from([checked(0)]);
        assert!(held_files(&[checked(0)], false, &downloaded).is_empty());
    }

    #[test]
    fn a_held_file_is_neither_downloaded_nor_recorded_again() {
        let record = RecordInMemory::default();
        let header = PlannedStore { len: 300 };
        let store = FileStoreRecord {
            held: BTreeSet::from([checked(0)]),
            record: Rc::new(record.start(&header, &[checked(0)])),
        };

        let held = store.fetch_unless_held(remote(0), destination(checked(0)));
        let missing = store.fetch_unless_held(remote(100), destination(checked(100)));

        assert!(held.is_none());
        assert!(missing.is_some());
        assert_eq!(record.lines::<_, CheckedFile>(&header), [checked(0)]);
    }
}
