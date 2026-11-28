// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use release::{BuiltImageFiles, BuiltImageStores, FileStore, Origin, StoredFile};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;

use crate::file_fetches::Fetch;
use crate::host::HostFailure;
use crate::install_failure::FilesKept;
use crate::kept_stores::{KeptStores, StoreRecord, start_record};
use crate::page::Storage;
use crate::release_files_failure::ReleaseFilesError;
use crate::remote_file::RemoteFile;
use crate::stored_copies::{CopyCheck, copy_stored_file};
use crate::stored_files::{Destination, StoreFile, StoredName, create_stored_file};

/// The length of the stored file of a file store, which names the content of its record.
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

    fn content(&self) -> (Sha256Digest, u64) {
        (self.sha256, self.size)
    }
}

/// The stored file that a run writes for a file store, with its record.
#[derive(Clone)]
pub(crate) struct StoreTarget<'r> {
    pub(crate) name: StoredName<'r>,
    pub(crate) record: Rc<StoreRecord<CheckedFile>>,
}

/// The records of the shared store and of the own store of each image of a release, in the order
/// of its images, and the stored files of an earlier run that the browser did not delete.
pub(crate) struct FileStoreRecords<'r> {
    pub(crate) shared: FileStoreRecord<'r>,
    pub(crate) images: Vec<FileStoreRecord<'r>>,
    pub(crate) files_kept: Option<FilesKept>,
}

/// The stored file of a file store that a run writes, and the files that it holds from an earlier
/// run, in place or copied.
pub(crate) struct FileStoreRecord<'r> {
    pub(crate) target: StoreTarget<'r>,
    held: BTreeSet<CheckedFile>,
}

/// A stored file of a file store that an earlier run left, with the files that its record lists
/// for its length.
struct KeptFileStore<'r> {
    name: StoredName<'r>,
    len: u64,
    files: Vec<CheckedFile>,
}

/// A file store of a release: its two stored files and the files that the release places in it.
struct PlannedFileStore<'p, 'r> {
    names: [StoredName<'r>; 2],
    planned: &'p FileStore<'r>,
}

/// The stored file that a run writes for a file store, the files that it holds in place and the
/// files that the run copies into it.
struct PlannedTarget<'r> {
    name: StoredName<'r>,
    len: u64,
    held: BTreeSet<CheckedFile>,
    copies: Vec<PlannedCopy<'r>>,
}

/// A copy of `file` from the stored file `from` of an earlier run, which holds it at `offset`.
struct PlannedCopy<'r> {
    from: StoredName<'r>,
    offset: u64,
    file: CheckedFile,
}

struct StorePlan<'r> {
    shared: PlannedTarget<'r>,
    images: Vec<PlannedTarget<'r>>,
    /// The kept stored files that the run does not write, which it removes once it copied what it
    /// reuses from them.
    earlier: Vec<StoredName<'r>>,
}

/// What filling the stored files of a run does in the page storage.
trait StoreFilling<'r> {
    /// Creates the stored file of `target` and starts its record.
    async fn start(
        &mut self,
        target: PlannedTarget<'r>,
    ) -> Result<FileStoreRecord<'r>, ReleaseFilesError>;

    fn copy(
        &mut self,
        copy: &PlannedCopy<'r>,
        to: &Destination<'r>,
    ) -> Result<CopyCheck, ReleaseFilesError>;

    async fn remove(&mut self, stored: StoredName<'r>) -> Result<(), HostFailure>;
}

struct PageStoreFilling<'s> {
    storage: &'s Storage,
    kept: &'s KeptStores,
}

/// The names of both stored files of each file store of `stores`, those of the shared one first.
pub(crate) fn file_store_names<'r>(
    stores: &BuiltImageStores<'r>,
) -> impl Iterator<Item = StoredName<'r>> {
    PlannedFileStore::all(stores).flat_map(|store| store.names)
}

impl<'r> FileStoreRecords<'r> {
    /// Starts the records of every file store of `stores`, the stores of every built image of a
    /// release, with what the stored files of an earlier run hold, also for the images that the
    /// run keeps.
    pub(crate) async fn start(
        storage: &Storage,
        kept: &KeptStores,
        stores: &BuiltImageStores<'r>,
    ) -> Result<Self, ReleaseFilesError> {
        let plan = StorePlan::of(stores, &kept_file_stores(storage, kept, stores));
        plan.fill(&mut PageStoreFilling { storage, kept }).await
    }
}

impl FileStoreRecord<'_> {
    /// The fetch of `file` into `to`, unless the store holds the file from an earlier run.
    pub(crate) fn fetch_unless_held<'a>(
        &self,
        file: RemoteFile,
        to: Destination<'a>,
    ) -> Option<Fetch<'a>> {
        (!self.held.contains(&CheckedFile::of(&to)))
            .then(|| Fetch::in_store(file, to, Rc::clone(&self.target.record)))
    }
}

fn kept_file_stores<'r>(
    storage: &Storage,
    kept: &KeptStores,
    stores: &BuiltImageStores<'r>,
) -> Vec<KeptFileStore<'r>> {
    file_store_names(stores)
        .filter_map(|name| {
            let len = kept.get(name)?.len;
            let files = kept
                .record_of(storage, name, PlannedStore { len })
                .recorded_slices()
                .to_vec();
            Some(KeptFileStore { name, len, files })
        })
        .collect()
}

impl<'r> StorePlan<'r> {
    /// Picks the stored file that each file store of `stores` writes, and the copies into it from
    /// the other `kept` stored files.
    fn of(stores: &BuiltImageStores<'r>, kept: &[KeptFileStore<'r>]) -> Self {
        let mut shared = PlannedFileStore::shared(&stores.shared).target(kept);
        let mut images: Vec<PlannedTarget<'r>> = stores
            .images
            .iter()
            .map(|files| PlannedFileStore::own(files).target(kept))
            .collect();
        let written: BTreeSet<String> = images
            .iter()
            .chain([&shared])
            .map(|target| target.name.to_string())
            .collect();
        let earlier: Vec<&KeptFileStore<'r>> = kept
            .iter()
            .filter(|store| !written.contains(&store.name.to_string()))
            .collect();
        let mut sources = BTreeMap::new();
        for store in &earlier {
            for file in &store.files {
                let _first_place_kept = sources.entry(file.content()).or_insert((store.name, file));
            }
        }
        let targets = [&mut shared].into_iter().chain(images.iter_mut());
        for (target, store) in targets.zip(PlannedFileStore::all(stores)) {
            target.copies = downloaded_files(store.planned)
                .into_iter()
                .filter(|file| !target.held.contains(file))
                .filter_map(|file| {
                    let &(from, kept) = sources.get(&file.content())?;
                    Some(PlannedCopy {
                        from,
                        offset: kept.offset,
                        file,
                    })
                })
                .collect();
        }
        Self {
            shared,
            images,
            earlier: earlier.into_iter().map(|store| store.name).collect(),
        }
    }

    /// Fills the stored file of each store in turn and removes each stored file of an earlier run
    /// once the last copy from it is done, or, when a copy finds it differing from its record, at
    /// once.
    async fn fill(
        self,
        filling: &mut impl StoreFilling<'r>,
    ) -> Result<FileStoreRecords<'r>, ReleaseFilesError> {
        let mut copies_left = BTreeMap::<String, usize>::new();
        for copy in self
            .images
            .iter()
            .chain([&self.shared])
            .flat_map(|t| &t.copies)
        {
            *copies_left.entry(copy.from.to_string()).or_default() += 1;
        }
        let mut run = CopyRun {
            filling,
            copies_left,
            dropped: BTreeSet::new(),
            files_kept: None,
        };
        for &name in &self.earlier {
            if !run.copies_left.contains_key(&name.to_string()) {
                run.remove(name).await;
            }
        }
        let shared = run.fill_target(self.shared).await?;
        let mut images = Vec::new();
        for target in self.images {
            images.push(run.fill_target(target).await?);
        }
        Ok(FileStoreRecords {
            shared,
            images,
            files_kept: run.files_kept,
        })
    }
}

/// The copies of a run in progress: how many copies each stored file of an earlier run still
/// serves, and those that a copy found differing from their record.
struct CopyRun<'f, F> {
    filling: &'f mut F,
    copies_left: BTreeMap<String, usize>,
    dropped: BTreeSet<String>,
    files_kept: Option<FilesKept>,
}

impl<'r, F: StoreFilling<'r>> CopyRun<'_, F> {
    async fn fill_target(
        &mut self,
        mut target: PlannedTarget<'r>,
    ) -> Result<FileStoreRecord<'r>, ReleaseFilesError> {
        let copies = std::mem::take(&mut target.copies);
        let mut record = self.filling.start(target).await?;
        for copy in copies {
            let source = copy.from.to_string();
            let left = self.copies_left.get_mut(&source).map_or(0, |left| {
                *left -= 1;
                *left
            });
            if self.dropped.contains(&source) {
                continue;
            }
            let to = Destination {
                name: record.target.name,
                offset: copy.file.offset,
                size: copy.file.size,
                sha256: copy.file.sha256,
            };
            match self.filling.copy(&copy, &to)? {
                CopyCheck::Listed => {
                    record.target.record.append_held_earlier(&copy.file)?;
                    let _new = record.held.insert(copy.file);
                    if left == 0 {
                        self.remove(copy.from).await;
                    }
                }
                CopyCheck::Differs => {
                    let _first_difference = self.dropped.insert(source);
                    self.remove(copy.from).await;
                }
            }
        }
        Ok(record)
    }

    /// Removes the stored file `stored` of an earlier run. A failure leaves only data that the next
    /// run removes, so the run goes on and reports it.
    async fn remove(&mut self, stored: StoredName<'r>) {
        if let Err(failure) = self.filling.remove(stored).await {
            let _first_failure_reported = self.files_kept.get_or_insert(FilesKept(failure));
        }
    }
}

impl<'r> StoreFilling<'r> for PageStoreFilling<'_> {
    async fn start(
        &mut self,
        target: PlannedTarget<'r>,
    ) -> Result<FileStoreRecord<'r>, ReleaseFilesError> {
        create_stored_file(self.storage, &target.name.to_string(), target.len).await?;
        let held: Vec<CheckedFile> = target.held.iter().copied().collect();
        let record = start_record(self.storage, target.name, &target.header(), &held).await?;
        Ok(target.with_record(record))
    }

    fn copy(
        &mut self,
        copy: &PlannedCopy<'r>,
        to: &Destination<'r>,
    ) -> Result<CopyCheck, ReleaseFilesError> {
        copy_stored_file(self.storage, copy.from, copy.offset, to)
    }

    async fn remove(&mut self, stored: StoredName<'r>) -> Result<(), HostFailure> {
        self.kept.remove(self.storage, stored).await
    }
}

impl<'p, 'r> PlannedFileStore<'p, 'r> {
    fn all(stores: &'p BuiltImageStores<'r>) -> impl Iterator<Item = Self> {
        [Self::shared(&stores.shared)]
            .into_iter()
            .chain(stores.images.iter().map(Self::own))
    }

    fn shared(planned: &'p FileStore<'r>) -> Self {
        Self {
            names: StoreFile::BOTH.map(StoredName::SharedStore),
            planned,
        }
    }

    fn own(files: &'p BuiltImageFiles<'r>) -> Self {
        Self {
            names: StoreFile::BOTH.map(|file| StoredName::OwnStore(files.partition, file)),
            planned: &files.unshared,
        }
    }

    /// The stored file whose writing reuses the most bytes: those that it holds in place and
    /// those that the other stored file holds elsewhere. Between two that reuse as many, the one
    /// that holds more in place, then the first one.
    fn target(self, kept: &[KeptFileStore<'r>]) -> PlannedTarget<'r> {
        let len = self.planned.len();
        let downloaded = downloaded_files(self.planned);
        let [first, second] = self.names.map(|name| {
            kept.iter()
                .find(|kept| kept.name.to_string() == name.to_string())
        });
        let candidate = |name,
                         written: Option<&KeptFileStore<'r>>,
                         other: Option<&KeptFileStore<'r>>| {
            let held = written
                .filter(|kept| kept.len == len)
                .map(|kept| held_files(&kept.files, &downloaded))
                .unwrap_or_default();
            let listed_in_other: BTreeSet<_> = other
                .iter()
                .flat_map(|kept| &kept.files)
                .map(CheckedFile::content)
                .collect();
            let held_bytes: u64 = held.iter().map(|file| file.size).sum();
            let copied_bytes: u64 = downloaded
                .iter()
                .filter(|file| !held.contains(file) && listed_in_other.contains(&file.content()))
                .map(|file| file.size)
                .sum();
            let rank = (held_bytes + copied_bytes, held_bytes);
            let target = PlannedTarget {
                name,
                len,
                held,
                copies: Vec::new(),
            };
            (rank, target)
        };
        let (first_rank, first_target) = candidate(self.names[0], first, second);
        let (second_rank, second_target) = candidate(self.names[1], second, first);
        if second_rank > first_rank {
            second_target
        } else {
            first_target
        }
    }
}

impl<'r> PlannedTarget<'r> {
    fn header(&self) -> PlannedStore {
        PlannedStore { len: self.len }
    }

    fn with_record(self, record: StoreRecord<CheckedFile>) -> FileStoreRecord<'r> {
        FileStoreRecord {
            target: StoreTarget {
                name: self.name,
                record: Rc::new(record),
            },
            held: self.held,
        }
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

/// The files of `downloaded` that the record of a stored file of the planned length lists.
fn held_files(
    recorded: &[CheckedFile],
    downloaded: &BTreeSet<CheckedFile>,
) -> BTreeSet<CheckedFile> {
    recorded
        .iter()
        .filter(|&file| downloaded.contains(file))
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;
    use release::{BuiltImage, PartitionName};
    use serde_json::{Map, json};

    use super::*;
    use crate::record_doubles::RecordInMemory;

    fn digest_text(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    fn digest(byte: u8) -> Sha256Digest {
        serde_json::from_value(json!(digest_text(byte))).unwrap()
    }

    /// A built image whose SHA-256 is `image` repeated, with free bytes of 5 bytes and, for each
    /// pair `(byte, size)`, a fetched file of `size` bytes whose SHA-256 is `byte` repeated.
    fn image_of(image: u8, files: &[(u8, u64)]) -> BuiltImage {
        let unfree_files: Map<_, _> = files
            .iter()
            .map(|&(byte, size)| {
                let blob = json!({
                    "source": 0,
                    "path": format!("file{byte}"),
                    "sha256": digest_text(byte),
                    "size": size,
                });
                (
                    format!("file{byte}"),
                    json!({"kind": "fetched", "blob": blob}),
                )
            })
            .collect();
        serde_json::from_value(json!({
            "size": 4096,
            "sha256": digest_text(image),
            "free_bytes": {"sha256": digest_text(image ^ 0xf0), "size": 5},
            "unfree_files": unfree_files,
        }))
        .unwrap()
    }

    /// The page storage of the runs of a test: the records of the stored files in memory, the
    /// SHA-256 of the files that a copy finds differing, and the stored files that runs removed.
    #[derive(Default)]
    struct MemoryFilling {
        records: BTreeMap<String, (u64, RecordInMemory)>,
        differing: BTreeSet<Sha256Digest>,
        removed: Vec<String>,
    }

    impl<'r> StoreFilling<'r> for MemoryFilling {
        async fn start(
            &mut self,
            target: PlannedTarget<'r>,
        ) -> Result<FileStoreRecord<'r>, ReleaseFilesError> {
            let memory = RecordInMemory::default();
            let held: Vec<CheckedFile> = target.held.iter().copied().collect();
            let record = memory.start(&target.header(), &held);
            let _earlier_record = self
                .records
                .insert(target.name.to_string(), (target.len, memory));
            Ok(target.with_record(record))
        }

        fn copy(
            &mut self,
            copy: &PlannedCopy<'r>,
            _to: &Destination<'r>,
        ) -> Result<CopyCheck, ReleaseFilesError> {
            Ok(if self.differing.contains(&copy.file.sha256) {
                CopyCheck::Differs
            } else {
                CopyCheck::Listed
            })
        }

        async fn remove(&mut self, stored: StoredName<'r>) -> Result<(), HostFailure> {
            let name = stored.to_string();
            let _removed_record = self.records.remove(&name);
            self.removed.push(name);
            Ok(())
        }
    }

    impl MemoryFilling {
        /// The stored files that the runs left, with the files that their records list.
        fn kept<'r>(&self, names: impl Iterator<Item = StoredName<'r>>) -> Vec<KeptFileStore<'r>> {
            names
                .filter_map(|name| {
                    let (len, memory) = self.records.get(&name.to_string())?;
                    let files = memory.lines(&PlannedStore { len: *len });
                    Some(KeptFileStore {
                        name,
                        len: *len,
                        files,
                    })
                })
                .collect()
        }
    }

    /// Runs the stores of `release` on `filling` like a run that keeps the images `kept`, and
    /// fetches and records every file of the other images that the stores do not hold. Returns
    /// the SHA-256 of the fetched files.
    fn run(
        filling: &mut MemoryFilling,
        release: &[(&PartitionName, &BuiltImage)],
        kept: &[&PartitionName],
    ) -> Vec<Sha256Digest> {
        let stores = BuiltImageStores::of(release.iter().copied());
        let left = filling.kept(file_store_names(&stores));
        let records = StorePlan::of(&stores, &left)
            .fill(filling)
            .now_or_never()
            .unwrap()
            .unwrap();
        let mut fetched = Vec::new();
        let mut fetched_shared = BTreeSet::new();
        for (files, own) in stores.images.iter().zip(&records.images) {
            if kept.contains(&files.partition) {
                continue;
            }
            let unshared = files.unshared.files().map(|file| (file, own));
            let shared_first = files
                .shared_used
                .iter()
                .filter(|file| fetched_shared.insert(file.sha256))
                .map(|file| (file, &records.shared));
            for (file, record) in unshared.chain(shared_first) {
                let to = Destination {
                    name: record.target.name,
                    offset: file.offset,
                    size: file.size,
                    sha256: file.sha256,
                };
                let remote = RemoteFile::Asset {
                    release: "1".to_owned(),
                    name: file.sha256.to_string(),
                    address: format!("https://release.example/{}", file.sha256),
                };
                if let Some(fetch) = record.fetch_unless_held(remote, to) {
                    fetch.record_checked().unwrap();
                    fetched.push(file.sha256);
                }
            }
        }
        fetched
    }

    fn partition(name: &str) -> PartitionName {
        name.parse().unwrap()
    }

    const RELEASE_FILES: [(u8, u64); 3] = [(1, 10), (2, 20), (3, 30)];

    #[test]
    fn a_second_run_of_the_same_release_fetches_no_file_that_the_first_one_fetched() {
        let system = partition("system");
        let image = image_of(0x10, &RELEASE_FILES);
        let mut filling = MemoryFilling::default();

        let first = run(&mut filling, &[(&system, &image)], &[]);
        let second = run(&mut filling, &[(&system, &image)], &[]);

        assert_eq!(first.len(), RELEASE_FILES.len() + 1);
        assert!(second.is_empty(), "{second:?}");
        assert!(filling.removed.is_empty(), "{:?}", filling.removed);
    }

    #[test]
    fn a_later_release_that_moves_the_files_copies_them_and_fetches_only_the_new_one() {
        let system = partition("system");
        let added_first_in_store = (0, 5);
        let later_files = [
            added_first_in_store,
            RELEASE_FILES[0],
            RELEASE_FILES[1],
            RELEASE_FILES[2],
        ];
        let (earlier, later) = (image_of(0x10, &RELEASE_FILES), image_of(0x10, &later_files));
        let mut filling = MemoryFilling::default();

        let _first = run(&mut filling, &[(&system, &earlier)], &[]);
        let second = run(&mut filling, &[(&system, &later)], &[]);
        let third = run(&mut filling, &[(&system, &later)], &[]);

        assert_eq!(second, [digest(0)]);
        let first_stored = StoredName::OwnStore(&system, StoreFile::First).to_string();
        assert_eq!(filling.removed, [first_stored]);
        assert!(third.is_empty(), "{third:?}");
    }

    #[test]
    fn a_file_replaced_by_one_of_the_same_size_leaves_the_moved_files_to_copy() {
        let system = partition("system");
        let same_sizes = [(1, 10), (2, 10), (3, 10)];
        let replaced_same_size = [(4, 10), (2, 10), (3, 10)];
        let (earlier, later) = (
            image_of(0x10, &same_sizes),
            image_of(0x10, &replaced_same_size),
        );
        let mut filling = MemoryFilling::default();

        let _first = run(&mut filling, &[(&system, &earlier)], &[]);
        let second = run(&mut filling, &[(&system, &later)], &[]);

        assert_eq!(second, [digest(4)]);
    }

    #[test]
    fn a_run_that_keeps_both_images_of_a_shared_file_leaves_it_for_a_later_release() {
        let (vendor, odm) = (partition("vendor"), partition("odm"));
        let shared = (9, 40);
        let first_vendor = image_of(0x10, &[RELEASE_FILES[0], shared]);
        let first_odm = image_of(0x20, &[RELEASE_FILES[1], shared]);
        let release = [(&vendor, &first_vendor), (&odm, &first_odm)];
        let later_vendor = image_of(0x30, &[RELEASE_FILES[0], shared]);
        let later_odm = image_of(0x40, &[RELEASE_FILES[1], shared]);
        let mut filling = MemoryFilling::default();

        let _first = run(&mut filling, &release, &[]);
        let _both_kept = run(&mut filling, &release, &[&vendor, &odm]);
        let later = run(
            &mut filling,
            &[(&vendor, &later_vendor), (&odm, &later_odm)],
            &[],
        );

        assert!(!later.contains(&digest(9)), "{later:?}");
    }

    #[test]
    fn a_copy_that_differs_drops_its_stored_file_and_the_run_fetches_what_it_held() {
        let system = partition("system");
        let added_first_in_store = (0, 5);
        let later_files = [
            added_first_in_store,
            RELEASE_FILES[0],
            RELEASE_FILES[1],
            RELEASE_FILES[2],
        ];
        let (earlier, later) = (image_of(0x10, &RELEASE_FILES), image_of(0x10, &later_files));
        let mut filling = MemoryFilling::default();

        let _first = run(&mut filling, &[(&system, &earlier)], &[]);
        let _first_listed_in_store_differs = filling.differing.insert(digest(1));
        let second = run(&mut filling, &[(&system, &later)], &[]);

        assert_eq!(
            second,
            [
                digest(0),
                digest(1),
                digest(2),
                digest(3),
                digest(0x10 ^ 0xf0)
            ]
        );
        let first_stored = StoredName::OwnStore(&system, StoreFile::First).to_string();
        assert_eq!(filling.removed, [first_stored]);
    }
}
