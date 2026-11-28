// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Write;
use std::iter;
use std::marker::PhantomData;

use byte_io::ByteSource;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::host::HostFailure;
use crate::host_sink::HostSink;
use crate::page::{KeptFile, Storage};
use crate::release_files_failure::{ReadFault, ReleaseFilesError};
use crate::stored_files::{Destination, StoredName, create_stored_file};

/// A record holds one JSON value per line: <https://jsonlines.org/> (checked 2026-11-28).
const LINE_END: u8 = b'\n';

/// A stored file that an earlier run left, with its record, if it left that too.
pub(crate) struct KeptStore {
    pub(crate) len: u64,
    record: Option<String>,
}

/// The stored files of an earlier run that this run keeps.
pub(crate) struct KeptStores(BTreeMap<String, KeptStore>);

/// A stored file that a run keeps from an earlier run, and the record that names its content.
struct NameToKeep {
    file: String,
    record: String,
}

impl KeptStores {
    /// Removes every stored file of an earlier run except the images `images` and the stores
    /// `stores` with their records, and returns those that it kept.
    pub(crate) async fn keep(
        storage: &Storage,
        images: &[Destination<'_>],
        stores: &[StoredName<'_>],
    ) -> Result<Self, ReleaseFilesError> {
        let names = names_to_keep(images, stores);
        let kept = storage
            .keep_files(
                names
                    .iter()
                    .flat_map(|name| [name.file.clone(), name.record.clone()])
                    .collect(),
            )
            .await?;
        Ok(Self::of(&kept, names))
    }

    fn of(kept: &[KeptFile], names: Vec<NameToKeep>) -> Self {
        let lens: BTreeMap<&str, u64> = kept
            .iter()
            .map(|file| (file.name.as_str(), file.size))
            .collect();
        Self(
            names
                .into_iter()
                .filter_map(|NameToKeep { file, record }| {
                    let len = *lens.get(file.as_str())?;
                    let record = lens.contains_key(record.as_str()).then_some(record);
                    Some((file, KeptStore { len, record }))
                })
                .collect(),
        )
    }

    pub(crate) fn get(&self, stored: StoredName<'_>) -> Option<&KeptStore> {
        self.0.get(&stored.to_string())
    }

    /// The kept store `store` with the finished slices that its record lists after `header`. A
    /// store without a record, or with a record of other content than `header` names, has none.
    pub(crate) fn record_of<'s, H, L>(
        &self,
        storage: &Storage,
        store: StoredName<'s>,
        header: H,
    ) -> RecordedStore<'s, H, L>
    where
        H: DeserializeOwned + PartialEq,
        L: DeserializeOwned,
    {
        let kept = self.get(store);
        let slices = kept
            .and_then(|kept| kept.read_record(storage))
            .and_then(|bytes| recorded_lines(&bytes, &header))
            .unwrap_or_default();
        RecordedStore {
            store,
            header,
            stored_len: kept.map(|kept| kept.len),
            slices,
        }
    }

    /// Removes the kept store `store` and its record, which this run does not use.
    pub(crate) async fn remove(
        &self,
        storage: &Storage,
        store: StoredName<'_>,
    ) -> Result<(), HostFailure> {
        let Some(kept) = self.get(store) else {
            return Ok(());
        };
        storage.remove_file(&store.to_string()).await?;
        if let Some(record) = &kept.record {
            storage.remove_file(record).await?;
        }
        Ok(())
    }
}

impl KeptStore {
    /// The bytes of the record of the kept file. A record that cannot be read names no content,
    /// like a record of other content, so the run writes it anew.
    pub(crate) fn read_record(&self, storage: &Storage) -> Option<Vec<u8>> {
        let record = storage.open_stored(self.record.as_ref()?).ok()?;
        record.read_up_to(0, record.len()).ok()
    }
}

fn names_to_keep(images: &[Destination<'_>], stores: &[StoredName<'_>]) -> Vec<NameToKeep> {
    let images = images.iter().map(|image| NameToKeep {
        file: image.name.to_string(),
        record: start_record_name(image.name),
    });
    let stores = stores.iter().map(|&store| NameToKeep {
        file: store.to_string(),
        record: finished_slices_name(store),
    });
    images.chain(stores).collect()
}

pub(crate) fn start_record_name(image: StoredName<'_>) -> String {
    StoredName::StartRecord(&image).to_string()
}

fn finished_slices_name(store: StoredName<'_>) -> String {
    StoredName::FinishedSlices(&store).to_string()
}

/// The lines after the first one of a record whose first line is `header`. A last line without
/// its line end was cut when a run ended, and is left out.
pub(crate) fn recorded_lines<H, L>(bytes: &[u8], header: &H) -> Option<Vec<L>>
where
    H: DeserializeOwned + PartialEq,
    L: DeserializeOwned,
{
    let mut lines = bytes
        .split_inclusive(|&byte| byte == LINE_END)
        .filter(|line| line.ends_with(&[LINE_END]));
    if serde_json::from_slice::<H>(lines.next()?).ok()? != *header {
        return None;
    }
    lines
        .map(|line| serde_json::from_slice(line).ok())
        .collect()
}

/// The bytes of a record that lists `lines` after `header`.
pub(crate) fn record_bytes<H: Serialize, L: Serialize>(header: &H, lines: &[L]) -> Vec<u8> {
    iter::once(json_line(header))
        .chain(lines.iter().map(json_line))
        .collect::<Vec<_>>()
        .concat()
}

fn json_line<T: Serialize>(value: &T) -> Vec<u8> {
    let mut line = serde_json::to_vec(value).expect("serde_json writes numbers and digests");
    line.push(LINE_END);
    line
}

/// A kept store as an earlier run recorded it, before this run writes its record anew.
pub(crate) struct RecordedStore<'s, H, L> {
    store: StoredName<'s>,
    header: H,
    stored_len: Option<u64>,
    slices: Vec<L>,
}

impl<H: Serialize, L: Serialize> RecordedStore<'_, H, L> {
    pub(crate) fn stored_len(&self) -> Option<u64> {
        self.stored_len
    }

    pub(crate) fn recorded_slices(&self) -> &[L] {
        &self.slices
    }

    /// Writes the record anew with the slices `kept`, for the slices that this run adds.
    pub(crate) async fn restart(
        &self,
        storage: &Storage,
        kept: &[L],
    ) -> Result<StoreRecord<L>, ReleaseFilesError> {
        start_record(storage, self.store, &self.header, kept).await
    }
}

/// Writes the record of `store` anew with `header` and the slices `kept`, for the slices that
/// this run adds.
pub(crate) async fn start_record<H: Serialize, L: Serialize>(
    storage: &Storage,
    store: StoredName<'_>,
    header: &H,
    kept: &[L],
) -> Result<StoreRecord<L>, ReleaseFilesError> {
    let name = finished_slices_name(store);
    create_stored_file(storage, &name, 0).await?;
    let sink = PageRecord {
        storage: storage.clone(),
        store: store.to_string(),
        sink: HostSink::open(storage.file_from(&name, 0)?)?,
        name: name.clone(),
    };
    StoreRecord::start(name, Box::new(sink), header, kept)
}

/// Where the lines of a record go.
pub(crate) trait RecordSink {
    /// Appends `lines` once the store holds every byte that they name.
    fn append(&mut self, lines: &[u8]) -> Result<(), ReleaseFilesError>;

    fn remove(self: Box<Self>) -> LocalBoxFuture<'static, Result<(), HostFailure>>;
}

/// The record of a store in page storage.
struct PageRecord {
    storage: Storage,
    store: String,
    name: String,
    sink: HostSink,
}

impl RecordSink for PageRecord {
    fn append(&mut self, lines: &[u8]) -> Result<(), ReleaseFilesError> {
        self.storage
            .flush_file(&self.store)
            .map_err(|source| ReleaseFilesError::store_write(&self.store, source))?;
        write_flushed(&mut self.sink, &self.name, lines)
    }

    fn remove(self: Box<Self>) -> LocalBoxFuture<'static, Result<(), HostFailure>> {
        async move { self.storage.remove_file(&self.name).await }.boxed_local()
    }
}

/// The record of the finished slices of a store, which lists them for the next run. A dropped
/// record takes no more lines.
pub(crate) struct StoreRecord<L> {
    name: String,
    held_earlier: Cell<bool>,
    sink: RefCell<Option<Box<dyn RecordSink>>>,
    line: PhantomData<L>,
}

impl<L: Serialize> StoreRecord<L> {
    /// Starts the record `name` in `sink` with `header` and the slices `kept` that the store holds
    /// from an earlier run.
    pub(crate) fn start<H: Serialize>(
        name: String,
        mut sink: Box<dyn RecordSink>,
        header: &H,
        kept: &[L],
    ) -> Result<Self, ReleaseFilesError> {
        sink.append(&record_bytes(header, kept))?;
        Ok(Self {
            name,
            held_earlier: Cell::new(!kept.is_empty()),
            sink: RefCell::new(Some(sink)),
            line: PhantomData,
        })
    }

    pub(crate) fn append(&self, line: &L) -> Result<(), ReleaseFilesError> {
        match &mut *self.sink.borrow_mut() {
            Some(sink) => sink.append(&json_line(line)),
            None => Ok(()),
        }
    }

    /// Appends `line` for bytes that this run took from a store of an earlier run.
    pub(crate) fn append_held_earlier(&self, line: &L) -> Result<(), ReleaseFilesError> {
        self.held_earlier.set(true);
        self.append(line)
    }
}

/// Writes the record `name` anew with `bytes`.
pub(crate) async fn write_record_anew(
    storage: &Storage,
    name: &str,
    bytes: &[u8],
) -> Result<(), ReleaseFilesError> {
    create_stored_file(storage, name, 0).await?;
    write_flushed(
        &mut HostSink::open(storage.file_from(name, 0)?)?,
        name,
        bytes,
    )
}

fn write_flushed(sink: &mut HostSink, name: &str, bytes: &[u8]) -> Result<(), ReleaseFilesError> {
    sink.write_all(bytes)
        .and_then(|()| sink.flush())
        .map_err(|source| ReleaseFilesError::store_write(name, source))
}

/// Passes on `result`. A failure that finds stored bytes differing from the release first drops
/// `records`, so that the next run downloads their bytes again instead of failing on them again.
pub(crate) async fn drop_records_on_difference<'r, L: 'r, T>(
    records: impl IntoIterator<Item = &'r StoreRecord<L>>,
    result: Result<T, ReleaseFilesError>,
) -> Result<T, ReleaseFilesError> {
    let failure = match result {
        Err(failure) if failure.read_fault() == ReadFault::BytesDiffer => failure,
        passed => return passed,
    };
    let mut held_earlier = false;
    for record in records {
        held_earlier |= record.held_earlier.get();
        let Some(sink) = record.sink.borrow_mut().take() else {
            continue;
        };
        if let Err(removal) = sink.remove().await {
            return Err(ReleaseFilesError::RecordNotDropped {
                failure: Box::new(failure),
                record: record.name.clone(),
                removal,
            });
        }
    }
    Err(if held_earlier {
        ReleaseFilesError::HeldBytesDiffer(Box::new(failure))
    } else {
        failure
    })
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use sha256::Sha256Digest;

    use super::*;
    use crate::record_doubles::RecordInMemory;
    use crate::remote_file::RemoteFile;
    use crate::retry::TransferFailure;

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    struct Listed {
        size: u64,
    }

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    struct Slice {
        start: u64,
        end: u64,
    }

    const LISTED: Listed = Listed { size: 100 };

    #[test]
    fn a_record_of_the_listed_content_keeps_every_slice_it_lists() {
        let slices = [Slice { start: 0, end: 10 }, Slice { start: 40, end: 60 }];
        assert_eq!(
            recorded_lines::<Listed, Slice>(&record_bytes(&LISTED, &slices), &LISTED),
            Some(Vec::from(slices))
        );
    }

    #[test]
    fn a_record_of_other_content_keeps_no_slice() {
        let other = record_bytes(&Listed { size: 99 }, &[Slice { start: 0, end: 10 }]);
        assert_eq!(recorded_lines::<Listed, Slice>(&other, &LISTED), None);
    }

    #[test]
    fn a_last_line_cut_by_an_ended_run_is_dropped_and_the_lines_before_it_kept() {
        let whole = record_bytes(
            &LISTED,
            &[Slice { start: 0, end: 10 }, Slice { start: 10, end: 20 }],
        );
        let cut = &whole[..whole.len() - 4];
        assert_eq!(
            recorded_lines::<Listed, Slice>(cut, &LISTED),
            Some(vec![Slice { start: 0, end: 10 }])
        );
    }

    #[test]
    fn a_record_cut_inside_its_first_line_keeps_no_slice() {
        let whole = record_bytes::<_, Slice>(&LISTED, &[]);
        assert_eq!(
            recorded_lines::<Listed, Slice>(&whole[..whole.len() - 1], &LISTED),
            None
        );
    }

    #[test]
    fn a_whole_line_that_is_no_slice_makes_the_record_unusable() {
        let mut unreadable = record_bytes(&LISTED, &[Slice { start: 0, end: 10 }]);
        unreadable.extend_from_slice(b"{\"start\":\"ten\"}\n");
        assert_eq!(recorded_lines::<Listed, Slice>(&unreadable, &LISTED), None);
    }

    fn differing_image() -> ReleaseFilesError {
        ReleaseFilesError::ImageDiffers {
            partition: "vendor".parse().unwrap(),
            listed: Sha256Digest::of(b"listed"),
            found: Sha256Digest::of(b"found"),
        }
    }

    fn dropped<T>(
        records: &[&StoreRecord<Slice>],
        result: Result<T, ReleaseFilesError>,
    ) -> Result<T, ReleaseFilesError> {
        drop_records_on_difference(records.iter().copied(), result)
            .now_or_never()
            .expect("a record in memory is removed at once")
    }

    #[test]
    fn differing_bytes_drop_every_record_and_say_so_when_an_earlier_run_held_some() {
        let (held, fresh) = (RecordInMemory::default(), RecordInMemory::default());
        let held_record = held.start(&LISTED, &[Slice { start: 0, end: 10 }]);
        let fresh_record = fresh.start(&LISTED, &[]);

        let failure = dropped::<()>(&[&held_record, &fresh_record], Err(differing_image()));

        assert!(held.is_removed() && fresh.is_removed());
        assert!(matches!(
            failure,
            Err(ReleaseFilesError::HeldBytesDiffer(_))
        ));
        held_record.append(&Slice { start: 10, end: 20 }).unwrap();
        assert_eq!(held.lines::<_, Slice>(&LISTED).len(), 1);
    }

    #[test]
    fn differing_bytes_that_only_this_run_stored_keep_their_failure() {
        let fresh = RecordInMemory::default();

        let failure = dropped::<()>(&[&fresh.start(&LISTED, &[])], Err(differing_image()));

        assert!(fresh.is_removed());
        assert!(matches!(
            failure,
            Err(ReleaseFilesError::ImageDiffers { .. })
        ));
    }

    #[test]
    fn a_failure_that_finds_no_difference_or_a_success_keeps_every_record() {
        let held = RecordInMemory::default();
        let record = held.start(&LISTED, &[Slice { start: 0, end: 10 }]);
        let lost = ReleaseFilesError::Fetch {
            file: RemoteFile::Stock("https://stock.example/firmware.7z".parse().unwrap()),
            failure: TransferFailure::Connection,
        };

        assert!(matches!(
            dropped::<()>(&[&record], Err(lost)),
            Err(ReleaseFilesError::Fetch { .. })
        ));
        assert!(matches!(dropped(&[&record], Ok(7)), Ok(7)));
        assert!(!held.is_removed());
    }

    #[test]
    fn a_record_that_cannot_be_removed_keeps_both_failures() {
        let stuck = RecordInMemory::failing_removal();

        let failure = dropped::<()>(&[&stuck.start(&LISTED, &[])], Err(differing_image()));

        assert!(matches!(
            failure,
            Err(ReleaseFilesError::RecordNotDropped { failure, .. })
                if matches!(*failure, ReleaseFilesError::ImageDiffers { .. })
        ));
    }
}
