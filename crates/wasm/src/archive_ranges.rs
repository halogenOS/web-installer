// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use byte_io::{ByteSource, READ_PIECE_LEN, clamp_len, to_len};
use image_archive::{ForwardWalk, ImageRanges, PieceLen};
use release::PartitionName;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::arrived_bytes::ArrivedBytes;
use crate::cpu_job::{CpuWork, JobFile, run_on_cpu};
use crate::filled_ranges::{FillAt, FillClaim};
use crate::image_archive_files::{
    PartDownload, StockArchive, StockPart, WrittenBytes, files_by_partition,
};
use crate::page::{RangeDownloadTarget, Storage, Transfer};
use crate::progress::{BlockDownload, BlockEdge, Progress};
use crate::range_arrival::{RangeArrival, RangeEnd};
use crate::release_files_failure::ReleaseFilesError;
use crate::remote_file::RemoteFile;
use crate::reset_decode::{ArchiveDecode, FromBlockStart, FromReset, ResetDecode};
use crate::stock_files::{StockFile, StockFilesRead, StockImageUnpack, total_size};

const MILLISECONDS_PER_SECOND: f64 = 1000.0;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn monotonic_milliseconds() -> f64;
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

pub(crate) async fn read_archive_files(
    storage: &Storage,
    archive: &StockArchive,
    built: &PartitionName,
    stock_files: &[StockFile],
) -> Result<(), ReleaseFilesError> {
    let total = total_size(stock_files);
    let mut copied_before = 0;
    for (partition, files) in files_by_partition(stock_files) {
        decode_from_ranges(storage, archive, partition, |parts| StockFilesRead {
            built: built.clone(),
            parts,
            partition: partition.clone(),
            files: files.iter().copied().cloned().collect(),
            copied_before,
            total,
        })
        .await?;
        copied_before += files.iter().map(|file| file.size).sum::<u64>();
    }
    Ok(())
}

pub(crate) async fn unpack_from_ranges(
    storage: &Storage,
    archive: &StockArchive,
    partition: &PartitionName,
    built: &PartitionName,
) -> Result<WrittenBytes, ReleaseFilesError> {
    decode_from_ranges(storage, archive, partition, |parts| StockImageUnpack {
        partition: built.clone(),
        stock_partition: partition.clone(),
        parts,
    })
    .await
}

async fn decode_from_ranges<W>(
    storage: &Storage,
    archive: &StockArchive,
    partition: &PartitionName,
    work: impl Fn(Vec<JobFile>) -> W,
) -> Result<W::Decoded, ReleaseFilesError>
where
    W: ArchiveDecode,
    FromBlockStart<W>: CpuWork<Reply = W::Decoded>,
    FromReset<W>: CpuWork<Reply = ResetDecode<W::Decoded>>,
{
    if let Some(parts) = archive.picked_files() {
        let decode = FromBlockStart {
            walked: None,
            work: work(parts),
        };
        return run_on_cpu(storage, decode).await;
    }
    let ranges = archive.archive.image_ranges(partition.as_str())?;
    match ranges {
        ImageRanges::FromBlockStart(walk) => {
            let range = walk.range();
            let download = block_download(&range, BlockEdge::Start);
            let arrived = report_arrival(storage, download);
            let walk = Rc::new(RefCell::new(walk));
            fetch_range(storage, &archive.parts, range, Some(&walk), &arrived).await?;
            report_checked(storage, download, &arrived);
            let decode = FromBlockStart {
                walked: walk.borrow().walked_starts(),
                work: work(archive.job_parts()),
            };
            run_on_cpu(storage, decode).await
        }
        ImageRanges::ToBlockEnd(mut search) => {
            let download = block_download(&search.range(), BlockEdge::End);
            let arrived = report_arrival(storage, download);
            let mut piece_len = PieceLen::default();
            loop {
                let range = search.next_piece(piece_len.get())?;
                let started = monotonic_milliseconds();
                fetch_range(storage, &archive.parts, range.clone(), None, &arrived).await?;
                piece_len.follow_speed(
                    downloaded_bytes(&archive.parts, &range),
                    elapsed_since(started),
                );
                for start in search.read_piece(read_range(&archive.parts, &range)?) {
                    let from_reset = FromReset {
                        start,
                        work: work(archive.job_parts()),
                    };
                    if let ResetDecode::Decoded(decoded) = run_on_cpu(storage, from_reset).await? {
                        report_checked(storage, download, &arrived);
                        return Ok(decoded);
                    }
                }
            }
        }
    }
}

fn block_download(range: &Range<u64>, read_from: BlockEdge) -> BlockDownload {
    BlockDownload {
        downloaded: 0,
        block: range.end - range.start,
        read_from,
    }
}

fn report_arrival(storage: &Storage, download: BlockDownload) -> ArrivedBytes {
    let page = storage.clone();
    ArrivedBytes::start(download.downloaded, download.block, move |downloaded| {
        page.report(&Progress::FetchingStockFirmware(BlockDownload {
            downloaded,
            ..download
        }));
    })
}

fn report_checked(storage: &Storage, download: BlockDownload, arrived: &ArrivedBytes) {
    storage.report(&Progress::StockFirmwareBlockChecked(BlockDownload {
        downloaded: arrived.done(),
        ..download
    }));
}

async fn fetch_range(
    storage: &Storage,
    parts: &[StockPart],
    range: Range<u64>,
    walk: Option<&Rc<RefCell<ForwardWalk>>>,
    arrived: &ArrivedBytes,
) -> Result<(), ReleaseFilesError> {
    for (part, in_part) in ranges_in_parts(parts, &range) {
        match part {
            StockPart::Ranged { bytes, download } => {
                download_range(storage, bytes, download, in_part, walk, arrived).await?;
            }
            StockPart::Picked { bytes, .. } => {
                if let Some(walk) = walk {
                    let _walked_without_a_download: u64 = walk_part_bytes(bytes, in_part, walk)?;
                }
            }
        }
        if walk.is_some_and(|walk| walk.borrow().is_complete()) {
            break;
        }
    }
    Ok(())
}

/// Fills `range` of the stored file `stored` of a part, or as much of it as `walk` needs. Bytes
/// that another download filled or fills are read from `stored`, the others are downloaded.
async fn download_range(
    storage: &Storage,
    stored: &Rc<dyn ByteSource>,
    download: &PartDownload,
    range: Range<u64>,
    walk: Option<&Rc<RefCell<ForwardWalk>>>,
    arrived: &ArrivedBytes,
) -> Result<(), ReleaseFilesError> {
    let mut at = range.start;
    while at < range.end && !walk.is_some_and(|walk| walk.borrow().is_complete()) {
        at = match download.filled.at(at, range.end).await {
            FillAt::Filled { end } => {
                let walked = match walk {
                    Some(walk) => walk_part_bytes(stored, at..end, walk)?,
                    None => end - at,
                };
                arrived.file(walked).add(walked);
                end
            }
            FillAt::Unclaimed(claim) => {
                download_claim(storage, download, claim, walk, arrived).await?
            }
        };
    }
    Ok(())
}

/// Downloads the bytes of `claim`, or as many of them as `walk` needs, and returns the offset in
/// the part after the last one stored.
async fn download_claim(
    storage: &Storage,
    download: &PartDownload,
    claim: FillClaim,
    walk: Option<&Rc<RefCell<ForwardWalk>>>,
    arrived: &ArrivedBytes,
) -> Result<u64, ReleaseFilesError> {
    let range = claim.range();
    let arrival = RangeArrival::new(claim, arrived.file(range.end - range.start), walk);
    let file = RemoteFile::Stock(download.address.clone());
    let target = RangeDownloadTarget {
        name: &download.stored,
        offset: range.start,
        length: range.end - range.start,
    };
    let transfer = storage
        .start_range_download(download.address.as_str(), &target, &arrival)?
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

/// Hands `walk` the bytes of `range` of `part` until it has every byte it needs, and returns how
/// many it took.
fn walk_part_bytes(
    part: &Rc<dyn ByteSource>,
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

fn read_range(parts: &[StockPart], range: &Range<u64>) -> Result<Vec<u8>, ReleaseFilesError> {
    let mut bytes = Vec::new();
    for (part, in_part) in ranges_in_parts(parts, range) {
        let mut piece = vec![0; clamp_len(in_part.end - in_part.start, usize::MAX)];
        part.bytes()
            .read_at(in_part.start, &mut piece)
            .map_err(ReleaseFilesError::archive_unreadable)?;
        bytes.extend(piece);
    }
    Ok(bytes)
}

fn downloaded_bytes(parts: &[StockPart], range: &Range<u64>) -> u64 {
    ranges_in_parts(parts, range)
        .filter(|(part, _)| matches!(part, StockPart::Ranged { .. }))
        .map(|(_, in_part)| in_part.end - in_part.start)
        .sum()
}

fn ranges_in_parts<'a>(
    parts: &'a [StockPart],
    range: &Range<u64>,
) -> impl Iterator<Item = (&'a StockPart, Range<u64>)> {
    parts
        .iter()
        .scan(0, |part_start, part| {
            let start = *part_start;
            *part_start += part.bytes().len();
            Some((part, start))
        })
        .filter_map(move |(part, part_start)| {
            let start = range.start.max(part_start);
            let end = range.end.min(part_start + part.bytes().len());
            (start < end).then(|| (part, start - part_start..end - part_start))
        })
}

fn elapsed_since(start: f64) -> Duration {
    let seconds = (monotonic_milliseconds() - start) / MILLISECONDS_PER_SECOND;
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}
