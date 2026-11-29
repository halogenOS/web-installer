// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use byte_io::{ByteSource, SourceCursor, clamp_len};
use futures_util::future::try_join_all;
use image_archive::{DecoderStart, ForwardWalk, ImageArchive, ImageRanges, PieceLen, WalkedStarts};
use release::{PartitionName, SourceIndex};
use wasm_bindgen::prelude::wasm_bindgen;

use crate::arrived_bytes::ArrivedBytes;
use crate::cpu_job::{CpuWork, JobFile, run_on_cpu};
use crate::firmware_source::FirmwareSource;
use crate::image_archive_files::{StockArchive, WrittenBytes, files_by_partition};
use crate::kept_stores::KeptStores;
use crate::page::{JobProgress, Storage};
use crate::progress::{BlockEdge, Progress};
use crate::release_files_failure::ReleaseFilesError;
use crate::reset_decode::{ArchiveDecode, FromBlockStart, FromReset, ResetDecode};
use crate::stock_file_jobs::{JobsProgress, StockFileJobs};
use crate::stock_files::{StockFile, StockImageUnpack, total_size};
use crate::stock_firmware_picks::PickedParts;
use crate::stored_parts::{
    StockPart, block_download, drop_part_records_on_difference, fill_parts, part_starts,
    ranges_in_parts, report_arrival, report_checked, walk_part_bytes,
};
use crate::stored_reads::{MissedBytes, read_in_rounds};

const MILLISECONDS_PER_SECOND: f64 = 1000.0;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn monotonic_milliseconds() -> f64;
}

pub(crate) async fn open_image_archive(
    storage: &Storage,
    kept: &KeptStores,
    source: SourceIndex,
    firmware: FirmwareSource<'_>,
    picked: &PickedParts,
) -> Result<StockArchive, ReleaseFilesError> {
    let parts =
        try_join_all((0..firmware.parts().len()).map(|index| {
            StockPart::open(storage, kept, picked.part(index), firmware, source, index)
        }))
        .await?;
    let opened = open_archive_from_stored_parts(&parts, async |ranges| {
        fill_parts(storage, &parts, ranges).await
    })
    .await;
    let archive = StockArchive {
        archive: drop_part_records_on_difference(&parts, opened).await?,
        parts,
    };
    if archive.picked_files().is_some() {
        storage.report(&Progress::StockFirmwareChecked);
    }
    Ok(archive)
}

async fn open_archive_from_stored_parts(
    parts: &[StockPart],
    fill: impl AsyncFnMut(Vec<Range<u64>>) -> Result<(), ReleaseFilesError>,
) -> Result<ImageArchive, ReleaseFilesError> {
    read_in_rounds(
        async || {
            let missed = MissedBytes::default();
            let opened = ImageArchive::open(
                part_starts(parts)
                    .map(|(part, start)| {
                        SourceCursor::new(Rc::new(part.view(missed.of_part_from(start))))
                    })
                    .collect(),
            );
            missed.resolve_read(opened.map_err(ReleaseFilesError::from))
        },
        fill,
    )
    .await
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
        let jobs = StockFileJobs {
            storage,
            archive,
            built,
            partition,
            files: &files,
            progress: Rc::new(JobsProgress::reported_to(
                storage,
                built,
                copied_before,
                total,
            )),
        };
        decode_from_ranges(storage, archive, partition, &jobs).await?;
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
    let unpack = OneJob {
        storage,
        archive,
        work: |parts| StockImageUnpack {
            partition: built.clone(),
            stock_partition: partition.clone(),
            parts,
        },
    };
    decode_from_ranges(storage, archive, partition, &unpack).await
}

/// The decode of the image of a partition, from the start of its block or from a reset that the
/// reset search found.
pub(crate) trait ImageDecode {
    type Decoded;

    /// The decode from the start of the block, with the decoder starts that the walk to the
    /// image passed, `None` where the engine walked no chunk headers.
    async fn decode_from_block_start(
        &self,
        walked: Option<WalkedStarts>,
    ) -> Result<Self::Decoded, ReleaseFilesError>;

    /// The decode from `start`, [`ResetDecode::NoResetHere`] where `start` turns out to be no
    /// reset.
    async fn decode_from_reset(
        &self,
        start: DecoderStart,
    ) -> Result<ResetDecode<Self::Decoded>, ReleaseFilesError>;
}

/// The decode of an image in one job, the work that `work` gives for the parts of `archive`.
struct OneJob<'s, F> {
    storage: &'s Storage,
    archive: &'s StockArchive,
    work: F,
}

impl<W, F> ImageDecode for OneJob<'_, F>
where
    F: Fn(Vec<JobFile>) -> W,
    W: ArchiveDecode,
    FromBlockStart<W>: CpuWork<Reply = W::Decoded, Report = JobProgress>,
    FromReset<W>: CpuWork<Reply = ResetDecode<W::Decoded>, Report = JobProgress>,
{
    type Decoded = W::Decoded;

    async fn decode_from_block_start(
        &self,
        walked: Option<WalkedStarts>,
    ) -> Result<W::Decoded, ReleaseFilesError> {
        let decode = FromBlockStart {
            walked,
            work: (self.work)(self.archive.job_parts()),
        };
        run_on_cpu(self.storage, decode).await
    }

    async fn decode_from_reset(
        &self,
        start: DecoderStart,
    ) -> Result<ResetDecode<W::Decoded>, ReleaseFilesError> {
        let decode = FromReset {
            start,
            walked: None,
            work: (self.work)(self.archive.job_parts()),
        };
        run_on_cpu(self.storage, decode).await
    }
}

async fn decode_from_ranges<D: ImageDecode>(
    storage: &Storage,
    archive: &StockArchive,
    partition: &PartitionName,
    decode: &D,
) -> Result<D::Decoded, ReleaseFilesError> {
    if archive.picked_files().is_some() {
        return decode.decode_from_block_start(None).await;
    }
    let ranges = archive.archive.image_ranges(partition.as_str())?;
    match ranges {
        ImageRanges::FromBlockStart(walk) => {
            let range = walk.range();
            let download = block_download(range.end - range.start, BlockEdge::Start);
            let arrived = report_arrival(storage, download);
            let walk = Rc::new(RefCell::new(walk));
            fetch_range(storage, &archive.parts, range, Some(&walk), &arrived).await?;
            report_checked(storage, download, &arrived);
            let walked = walk.borrow().walked_starts();
            decode.decode_from_block_start(walked).await
        }
        ImageRanges::ToBlockEnd(mut search) => {
            let block = search.range();
            let download = block_download(block.end - block.start, BlockEdge::End);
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
                    if let ResetDecode::Decoded(decoded) = decode.decode_from_reset(start).await? {
                        report_checked(storage, download, &arrived);
                        return Ok(decoded);
                    }
                }
            }
        }
    }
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
            StockPart::Ranged(download) => {
                download
                    .download_range(storage, in_part, walk, arrived)
                    .await?;
            }
            StockPart::Picked { bytes, .. } => {
                if let Some(walk) = walk {
                    let _walked_without_a_download: u64 =
                        walk_part_bytes(bytes.as_ref(), in_part, walk)?;
                }
            }
        }
        if walk.is_some_and(|walk| walk.borrow().is_complete()) {
            break;
        }
    }
    Ok(())
}

fn read_range(parts: &[StockPart], range: &Range<u64>) -> Result<Vec<u8>, ReleaseFilesError> {
    let mut bytes = Vec::new();
    for (part, in_part) in ranges_in_parts(parts, range) {
        let mut piece = vec![0; clamp_len(in_part.end - in_part.start, usize::MAX)];
        part.view(MissedBytes::default())
            .read_at(in_part.start, &mut piece)
            .map_err(ReleaseFilesError::archive_unreadable)?;
        bytes.extend(piece);
    }
    Ok(bytes)
}

fn downloaded_bytes(parts: &[StockPart], range: &Range<u64>) -> u64 {
    ranges_in_parts(parts, range)
        .filter(|(part, _)| matches!(part, StockPart::Ranged(_)))
        .map(|(_, in_part)| in_part.end - in_part.start)
        .sum()
}

fn elapsed_since(start: f64) -> Duration {
    let seconds = (monotonic_milliseconds() - start) / MILLISECONDS_PER_SECOND;
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;
    use crate::filled_ranges::StoredLayout;
    use crate::stock_part_doubles::{
        archive_bytes, fill_as_downloaded, filled_ranges, ranged_part,
    };

    #[test]
    fn the_header_opens_from_a_part_once_it_holds_the_bytes_that_earlier_opens_missed() {
        let parts = [ranged_part(archive_bytes(), StoredLayout::AtPartOffsets)];
        let mut fills = 0;

        let opened = open_archive_from_stored_parts(&parts, async |ranges| {
            fills += 1;
            for range in &ranges {
                fill_as_downloaded(filled_ranges(&parts[0]), range);
            }
            Ok(())
        })
        .now_or_never()
        .expect("a fill in memory never waits");

        assert!(opened.is_ok());
        assert_ne!(fills, 0);
    }
}
