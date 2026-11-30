// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::fmt;
use std::io::Write;
use std::num::NonZeroU64;
use std::ops::Range;
use std::rc::Rc;

use byte_io::{ByteSource, READ_PIECE_LEN, clamp_len, to_len};
use futures_util::future::try_join_all;
use image_archive::ForwardWalk;
use release::{SourceIndex, StockPackage, StockPackageAddress};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use tsify::Tsify;

use crate::arrived_bytes::ArrivedBytes;
use crate::claim_len::ClaimLen;
use crate::claim_record::ClaimRecord;
use crate::cpu_job::JobFile;
use crate::cpu_page::CpuStorage;
use crate::filled_ranges::{FillAt, FillClaim, FilledRanges, StoredLayout};
use crate::firmware_source::FirmwareSource;
use crate::host::HostFailure;
use crate::host_sink::HostSink;
use crate::kept_stores::{KeptStores, RecordedStore, StoreRecord, drop_records_on_difference};
use crate::page::{RangeDownloadTarget, Storage, StoredRange, Transfer};
use crate::progress::{BlockDownload, BlockEdge, Progress};
use crate::range_arrival::{RangeArrival, RangeEnd};
use crate::release_files_failure::{PackageReading, ReleaseFilesError};
use crate::remote_file::RemoteFile;
use crate::stock_firmware_picks::{PartReading, ProbedByte};
use crate::stored_files::{StoredName, create_stored_file};
use crate::stored_pieces::{StoredPiece, StoredPieces};
use crate::stored_reads::{MissedBytes, PartiallyStoredPart, merge_ranges};

pub(crate) enum StockPart {
    Picked {
        bytes: Rc<dyn ByteSource>,
        file: JobFile,
    },
    Ranged(PartDownload),
}

pub(crate) struct PartDownload {
    pub(crate) address: StockPackageAddress,
    pub(crate) len: u64,
    pub(crate) stored_name: String,
    pub(crate) stored: Rc<dyn ByteSource>,
    pub(crate) filled: FilledRanges,
    pub(crate) record: Rc<StoreRecord<StoredPiece>>,
    /// The length of each range that a read claims, which follows the speed at which the claims
    /// of the part were stored.
    pub(crate) claim_len: ClaimLen,
}

/// The listed part whose bytes a stored part holds, which names the content of its record.
#[derive(Deserialize, PartialEq, Serialize)]
struct ListedPart {
    sha256: Sha256Digest,
    size: u64,
}

impl ListedPart {
    fn of(package: &StockPackage) -> Self {
        Self {
            sha256: package.sha256,
            size: package.size,
        }
    }
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct JobPart {
    file: JobFile,
    len: u64,
    held: StoredPieces,
}

#[derive(Debug)]
pub(crate) struct RangeEndedEarly {
    file: RemoteFile,
    range: Range<u64>,
    received: u64,
}

impl fmt::Display for RangeEndedEarly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            file,
            range,
            received,
        } = self;
        write!(
            f,
            "The server sent {received} of the {} bytes from byte {} of {file}",
            range.end - range.start,
            range.start
        )
    }
}

impl StockPart {
    pub(crate) async fn open(
        storage: &Storage,
        kept: &KeptStores,
        reading: PartReading<'_>,
        firmware: FirmwareSource<'_>,
        source: SourceIndex,
        part: usize,
    ) -> Result<Self, ReleaseFilesError> {
        let name = StoredName::StockPart {
            source,
            part,
            firmware,
        };
        let probed = match reading {
            PartReading::Picked(picked) => {
                kept.remove(storage, name).await?;
                return Ok(Self::Picked {
                    bytes: Rc::clone(&picked.bytes),
                    file: picked.job_file(),
                });
            }
            PartReading::ByRange { probed } => probed,
        };
        let stored_name = name.to_string();
        let package = &firmware.parts()[part];
        let (recorded, layout, held) = recorded_part(storage, kept, name, firmware, package);
        create_stored_file(storage, &stored_name, layout.created_len(package.size)).await?;
        let record = recorded.restart(storage, held.pieces()).await?;
        let download = PartDownload {
            address: package.address.clone(),
            len: package.size,
            stored: Rc::new(storage.open_stored(&stored_name)?),
            stored_name,
            filled: FilledRanges::new(layout, held),
            record: Rc::new(record),
            claim_len: ClaimLen::default(),
        };
        if let Some(probed) = probed {
            download.store_probed_byte(storage, probed).await?;
        }
        Ok(Self::Ranged(download))
    }

    pub(crate) fn len(&self) -> u64 {
        match self {
            Self::Picked { bytes, .. } => bytes.len(),
            Self::Ranged(download) => download.len,
        }
    }

    pub(crate) fn view(&self, missed: MissedBytes) -> PartiallyStoredPart {
        match self {
            Self::Picked { bytes, .. } => PartiallyStoredPart::new(
                Rc::clone(bytes),
                bytes.len(),
                StoredPieces::whole(bytes.len()),
                missed,
            ),
            Self::Ranged(download) => download.view(missed),
        }
    }

    pub(crate) fn job_file(&self) -> JobFile {
        match self {
            Self::Picked { file, .. } => file.clone(),
            Self::Ranged(download) => JobFile::Filling {
                name: download.stored_name.clone(),
            },
        }
    }

    pub(crate) fn job_part(&self) -> JobPart {
        JobPart {
            file: self.job_file(),
            len: self.len(),
            held: match self {
                Self::Picked { bytes, .. } => StoredPieces::whole(bytes.len()),
                Self::Ranged(download) => download.filled.held(),
            },
        }
    }

    fn record(&self) -> Option<&StoreRecord<StoredPiece>> {
        match self {
            Self::Picked { .. } => None,
            Self::Ranged(download) => Some(&download.record),
        }
    }

    pub(crate) fn package_reading(&self) -> PackageReading {
        match self {
            Self::Picked { .. } => PackageReading::PickedFile,
            Self::Ranged(_) => PackageReading::Address,
        }
    }

    async fn fill(
        &self,
        storage: &Storage,
        range: Range<u64>,
        arrived: &ArrivedBytes,
    ) -> Result<(), ReleaseFilesError> {
        match self {
            Self::Ranged(download) => download.download_range(storage, range, None, arrived).await,
            Self::Picked { file, .. } => Err(HostFailure::contract_violation(format!(
                "a read missed the bytes {}..{} of the picked file {}, which holds all its bytes",
                range.start,
                range.end,
                file.name()
            ))
            .into()),
        }
    }
}

impl PartDownload {
    fn view(&self, missed: MissedBytes) -> PartiallyStoredPart {
        PartiallyStoredPart::new(
            Rc::clone(&self.stored),
            self.len,
            self.filled.held(),
            missed,
        )
    }

    /// Stores `probed`, the byte that the probe of the part downloaded, so that no read asks for it
    /// again.
    async fn store_probed_byte(
        &self,
        storage: &Storage,
        probed: ProbedByte,
    ) -> Result<(), ReleaseFilesError> {
        let FillAt::Unclaimed(claim) = self
            .filled
            .at(probed.offset, probed.offset + 1, NonZeroU64::MIN)
            .await
        else {
            return Ok(());
        };
        HostSink::open(storage.file_from(&self.stored_name, claim.stored_at())?)?
            .write_all(&[probed.byte])
            .map_err(|source| ReleaseFilesError::store_write(&self.stored_name, source))?;
        claim.fill(0, 1);
        ClaimRecord::new(Rc::clone(&self.record), &claim, self.len).record_up_to(1)
    }

    /// Fills `range` of the stored file of the part, or as much of it as `walk` needs. Bytes that
    /// another download filled or fills are read from the stored file, the others are downloaded
    /// one claim after another, each claim to its last byte.
    pub(crate) async fn download_range(
        &self,
        storage: &Storage,
        range: Range<u64>,
        walk: Option<&Rc<RefCell<ForwardWalk>>>,
        arrived: &ArrivedBytes,
    ) -> Result<(), ReleaseFilesError> {
        let mut at = range.start;
        while at < range.end && !walk.is_some_and(|walk| walk.borrow().is_complete()) {
            at = match self.filled.at(at, range.end, self.claim_len.get()).await {
                FillAt::Filled { end } => {
                    let walked = match walk {
                        Some(walk) => {
                            walk_part_bytes(&self.view(MissedBytes::default()), at..end, walk)?
                        }
                        None => end - at,
                    };
                    arrived.file(walked).add(walked);
                    end
                }
                FillAt::Unclaimed(claim) => {
                    self.download_claim(storage, claim, walk, arrived).await?
                }
            };
        }
        Ok(())
    }

    /// Downloads the bytes of `claim`, handing `walk` those that it needs, and returns the offset
    /// in the part after the last one stored.
    async fn download_claim(
        &self,
        storage: &Storage,
        claim: FillClaim,
        walk: Option<&Rc<RefCell<ForwardWalk>>>,
        arrived: &ArrivedBytes,
    ) -> Result<u64, ReleaseFilesError> {
        let range = claim.range();
        let target = RangeDownloadTarget {
            name: &self.stored_name,
            offset: range.start,
            length: range.end - range.start,
            stored_at: claim.stored_at(),
        };
        let record = ClaimRecord::new(Rc::clone(&self.record), &claim, self.len);
        let arrival = RangeArrival::new(claim, arrived.file(range.end - range.start), walk, record);
        let file = RemoteFile::Stock(self.address.clone());
        let transfer = storage
            .start_range_download(self.address.as_str(), &target, &arrival)?
            .end()
            .await?;
        arrival.record_taken()?;
        match transfer {
            Transfer::Failed { failure } => Err(ReleaseFilesError::Fetch { file, failure }),
            Transfer::Received {
                value:
                    StoredRange {
                        stored,
                        last_attempt,
                    },
            } => match arrival.end()? {
                RangeEnd::Complete => {
                    self.claim_len
                        .follow(last_attempt.bytes, last_attempt.elapsed());
                    Ok(range.start + stored)
                }
                RangeEnd::EndedEarly { received } => {
                    Err(ReleaseFilesError::RangeEndedEarly(RangeEndedEarly {
                        file,
                        range,
                        received,
                    }))
                }
            },
        }
    }
}

impl JobPart {
    pub(crate) fn open(
        self,
        page: &CpuStorage,
        missed: MissedBytes,
    ) -> Result<PartiallyStoredPart, ReleaseFilesError> {
        let stored = page
            .read_job_file(&self.file)
            .map_err(|source| self.file.wrap_read_error(source))?;
        Ok(PartiallyStoredPart::new(
            Rc::new(stored),
            self.len,
            self.held,
            missed,
        ))
    }
}

/// The first byte of part `part` of `firmware`, the firmware of `source`, that its kept store
/// lacks, `None` where the kept store holds every byte of the part.
pub(crate) fn first_missing_byte(
    storage: &Storage,
    kept: &KeptStores,
    firmware: FirmwareSource<'_>,
    source: SourceIndex,
    part: usize,
) -> Option<u64> {
    let name = StoredName::StockPart {
        source,
        part,
        firmware,
    };
    let package = &firmware.parts()[part];
    let (_, _, held) = recorded_part(storage, kept, name, firmware, package);
    held.missing_from(0..package.size)
        .first()
        .map(|missing| missing.start)
}

/// The kept store `name` of `package`, a part of `firmware`, as an earlier run recorded it, with
/// the layout of its stored file and the bytes that it keeps.
fn recorded_part<'s>(
    storage: &Storage,
    kept: &KeptStores,
    name: StoredName<'s>,
    firmware: FirmwareSource<'_>,
    package: &StockPackage,
) -> (
    RecordedStore<'s, ListedPart, StoredPiece>,
    StoredLayout,
    StoredPieces,
) {
    let recorded = kept.record_of(storage, name, ListedPart::of(package));
    let (layout, held) = kept_part(
        recorded.recorded_slices().to_vec(),
        firmware.stored_layout(),
        recorded.stored_len(),
        package.size,
    );
    (recorded, layout, held)
}

/// The layout of a stored part of `part_len` bytes and the bytes that it keeps: those that its
/// record lists, when the kept stored file of `stored_len` bytes holds them. Otherwise the part
/// starts over in a new stored file.
fn kept_part(
    recorded: Vec<StoredPiece>,
    new: StoredLayout,
    stored_len: Option<u64>,
    part_len: u64,
) -> (StoredLayout, StoredPieces) {
    StoredPieces::joined_from_record(recorded)
        .ok()
        .and_then(|held| Some((new.kept(stored_len?, part_len, &held)?, held)))
        .unwrap_or((new, StoredPieces::default()))
}

/// Passes on `result`, after dropping the records of `parts` when it finds that their stored bytes
/// differ from the release.
pub(crate) async fn drop_part_records_on_difference<T>(
    parts: &[StockPart],
    result: Result<T, ReleaseFilesError>,
) -> Result<T, ReleaseFilesError> {
    drop_records_on_difference(parts.iter().filter_map(StockPart::record), result).await
}

pub(crate) async fn fill_parts(
    storage: &Storage,
    parts: &[StockPart],
    ranges: Vec<Range<u64>>,
) -> Result<(), ReleaseFilesError> {
    let ranges = merge_ranges(ranges);
    let download = block_download(
        ranges.iter().map(|range| range.end - range.start).sum(),
        BlockEdge::Start,
    );
    let arrived = report_arrival(storage, download);
    let _every_range_filled: Vec<()> = try_join_all(
        ranges
            .iter()
            .flat_map(|range| ranges_in_parts(parts, range))
            .map(|(part, in_part)| part.fill(storage, in_part, &arrived)),
    )
    .await?;
    report_checked(storage, download, &arrived);
    Ok(())
}

pub(crate) fn block_download(block: u64, read_from: BlockEdge) -> BlockDownload {
    BlockDownload {
        downloaded: 0,
        block,
        read_from,
    }
}

pub(crate) fn report_arrival(storage: &Storage, download: BlockDownload) -> ArrivedBytes {
    let page = storage.clone();
    ArrivedBytes::start(download.downloaded, download.block, move |downloaded| {
        page.report(&Progress::FetchingStockFirmware(BlockDownload {
            downloaded,
            ..download
        }));
    })
}

pub(crate) fn report_checked(storage: &Storage, download: BlockDownload, arrived: &ArrivedBytes) {
    storage.report(&Progress::StockFirmwareBlockChecked(BlockDownload {
        downloaded: arrived.done(),
        ..download
    }));
}

/// Hands `walk` the bytes of `range` of `part` until it has every byte it needs, and returns how
/// many it took.
pub(crate) fn walk_part_bytes(
    part: &dyn ByteSource,
    range: Range<u64>,
    walk: &Rc<RefCell<ForwardWalk>>,
) -> Result<u64, ReleaseFilesError> {
    let mut at = range.start;
    while at < range.end && !walk.borrow().is_complete() {
        let mut piece = vec![0; clamp_len(range.end - at, READ_PIECE_LEN.get())];
        part.read_at(at, &mut piece)
            .map_err(ReleaseFilesError::archive_unreadable)?;
        at += to_len(walk.borrow_mut().take(&piece)?);
    }
    Ok(at - range.start)
}

pub(crate) fn ranges_in_parts<'a>(
    parts: &'a [StockPart],
    range: &Range<u64>,
) -> impl Iterator<Item = (&'a StockPart, Range<u64>)> {
    part_starts(parts).filter_map(move |(part, part_start)| {
        let start = range.start.max(part_start);
        let end = range.end.min(part_start + part.len());
        (start < end).then(|| (part, start - part_start..end - part_start))
    })
}

pub(crate) fn part_starts(parts: &[StockPart]) -> impl Iterator<Item = (&StockPart, u64)> {
    parts.iter().scan(0, |part_start, part| {
        let start = *part_start;
        *part_start += part.len();
        Some((part, start))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PART_LEN: u64 = 1000;

    fn piece(part: Range<u64>, stored_at: u64) -> StoredPiece {
        StoredPiece { part, stored_at }
    }

    #[test]
    fn a_stored_part_of_the_listed_length_keeps_the_pieces_its_record_lists() {
        let recorded = vec![piece(600..900, 600), piece(0..100, 0)];

        let (layout, held) = kept_part(
            recorded,
            StoredLayout::AtPartOffsets,
            Some(PART_LEN),
            PART_LEN,
        );

        assert!(matches!(layout, StoredLayout::AtPartOffsets));
        assert_eq!(held.missing_from(0..PART_LEN), [100..600, 900..PART_LEN]);
    }

    #[test]
    fn a_part_stored_in_arrival_order_places_new_ranges_after_its_stored_file() {
        let recorded = vec![piece(500..600, 0), piece(0..50, 100)];

        let (layout, _) = kept_part(
            recorded,
            StoredLayout::InArrivalOrder { end: 0 },
            Some(200),
            PART_LEN,
        );

        assert_eq!(layout.created_len(PART_LEN), 200);
    }

    #[test]
    fn a_stored_part_that_is_gone_starts_over_with_its_record_dropped() {
        for new in [
            StoredLayout::AtPartOffsets,
            StoredLayout::InArrivalOrder { end: 0 },
        ] {
            let (layout, held) = kept_part(vec![piece(0..100, 0)], new, None, PART_LEN);

            let whole = 0..PART_LEN;
            assert_eq!(layout.created_len(PART_LEN), new.created_len(PART_LEN));
            assert_eq!(held.missing_from(0..PART_LEN), [whole]);
        }
    }

    #[test]
    fn a_record_of_pieces_that_overlap_starts_the_part_over() {
        let recorded = vec![piece(0..100, 0), piece(50..150, 50)];

        let (_, held) = kept_part(
            recorded,
            StoredLayout::AtPartOffsets,
            Some(PART_LEN),
            PART_LEN,
        );

        let whole = 0..PART_LEN;
        assert_eq!(held.missing_from(0..PART_LEN), [whole]);
    }

    #[test]
    fn a_part_stored_at_its_offsets_starts_over_when_its_record_places_a_piece_elsewhere() {
        let recorded = vec![piece(0..100, 0), piece(200..300, 100)];

        let (_, held) = kept_part(
            recorded,
            StoredLayout::AtPartOffsets,
            Some(PART_LEN),
            PART_LEN,
        );

        let whole = 0..PART_LEN;
        assert_eq!(held.missing_from(0..PART_LEN), [whole]);
    }
}
