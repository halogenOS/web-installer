// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use byte_io::{ByteSource, READ_PIECE_LEN, clamp_len, to_len};
use futures_util::future::try_join_all;
use image_archive::ForwardWalk;
use release::{SourceIndex, StockPackageAddress};
use serde::{Deserialize, Serialize};
use tsify::Tsify;

use crate::arrived_bytes::ArrivedBytes;
use crate::cpu_job::JobFile;
use crate::cpu_page::CpuStorage;
use crate::filled_ranges::{FillAt, FillClaim, FilledRanges};
use crate::firmware_source::FirmwareSource;
use crate::host::HostFailure;
use crate::page::{RangeDownloadTarget, Storage, Transfer};
use crate::picked_files::Picked;
use crate::progress::{BlockDownload, BlockEdge, Progress};
use crate::range_arrival::{RangeArrival, RangeEnd};
use crate::release_files_failure::{PackageReading, ReleaseFilesError};
use crate::remote_file::RemoteFile;
use crate::stored_files::{StoredName, create_stored_file};
use crate::stored_pieces::StoredPieces;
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
        picked: Option<&Picked>,
        firmware: FirmwareSource<'_>,
        source: SourceIndex,
        part: usize,
    ) -> Result<Self, ReleaseFilesError> {
        if let Some(picked) = picked {
            return Ok(Self::Picked {
                bytes: Rc::clone(&picked.bytes),
                file: picked.job_file(),
            });
        }
        let stored_name = StoredName::StockPart {
            source,
            part,
            firmware,
        }
        .to_string();
        let package = &firmware.parts()[part];
        let layout = firmware.stored_layout();
        create_stored_file(storage, &stored_name, layout.created_len(package.size)).await?;
        Ok(Self::Ranged(PartDownload {
            address: package.address.clone(),
            len: package.size,
            stored: Rc::new(storage.open_stored(&stored_name)?),
            stored_name,
            filled: FilledRanges::new(layout),
        }))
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

    /// Fills `range` of the stored file of the part, or as much of it as `walk` needs. Bytes that
    /// another download filled or fills are read from the stored file, the others are downloaded.
    pub(crate) async fn download_range(
        &self,
        storage: &Storage,
        range: Range<u64>,
        walk: Option<&Rc<RefCell<ForwardWalk>>>,
        arrived: &ArrivedBytes,
    ) -> Result<(), ReleaseFilesError> {
        let mut at = range.start;
        while at < range.end && !walk.is_some_and(|walk| walk.borrow().is_complete()) {
            at = match self.filled.at(at, range.end).await {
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

    /// Downloads the bytes of `claim`, or as many of them as `walk` needs, and returns the offset in
    /// the part after the last one stored.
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
        let arrival = RangeArrival::new(claim, arrived.file(range.end - range.start), walk);
        let file = RemoteFile::Stock(self.address.clone());
        let transfer = storage
            .start_range_download(self.address.as_str(), &target, &arrival)?
            .end()
            .await?;
        match transfer {
            Transfer::Failed { failure } => Err(ReleaseFilesError::Fetch { file, failure }),
            Transfer::Received { value: stored } => match arrival.end()? {
                RangeEnd::Complete => Ok(range.start + stored),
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
    pub(crate) async fn open(
        self,
        page: &CpuStorage,
        missed: MissedBytes,
    ) -> Result<PartiallyStoredPart, ReleaseFilesError> {
        let stored = page
            .read_job_file(&self.file)
            .await
            .map_err(|source| self.file.wrap_read_error(source))?;
        Ok(PartiallyStoredPart::new(
            Rc::new(stored),
            self.len,
            self.held,
            missed,
        ))
    }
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
