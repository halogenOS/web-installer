// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::Cursor;
use std::num::NonZeroU64;
use std::ops::Range;
use std::rc::Rc;

use byte_io::{ByteSource, MemorySource};
use futures_util::FutureExt;
use release::SourceIndex;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};

use crate::claim_len::ClaimLen;
use crate::filled_ranges::{FillAt, FillClaim, FilledRanges, StoredLayout};
use crate::firmware_source::FirmwareSource;
use crate::record_doubles::RecordInMemory;
use crate::stored_files::StoredName;
use crate::stored_parts::{PartDownload, StockPart};
use crate::stored_pieces::{StoredPiece, StoredPieces};

pub(crate) const STORED_PART: StoredName<'static> = StoredName::StockPart {
    source: SourceIndex(0),
    part: 0,
    firmware: FirmwareSource::ImageArchive(&[]),
};

/// A claim length that bounds no claim, for reads whose claim length the test does not look at.
pub(crate) const ANY_CLAIM_LEN: NonZeroU64 = NonZeroU64::MAX;

/// The bytes of a 7z archive whose block holds each named image of 4096 copies of its byte, in
/// the order given.
pub(crate) fn archive_of_images(images: &[(&str, u8)]) -> Vec<u8> {
    let contents: Vec<[u8; 4096]> = images.iter().map(|&(_, byte)| [byte; 4096]).collect();
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    let _entries = writer
        .push_archive_entries(
            images
                .iter()
                .map(|&(name, _)| ArchiveEntry::new_file(name))
                .collect(),
            contents
                .iter()
                .map(|content| SourceReader::new(&content[..]))
                .collect(),
        )
        .unwrap();
    writer.finish().unwrap().into_inner()
}

pub(crate) fn archive_bytes() -> Rc<dyn ByteSource> {
    Rc::new(MemorySource::new(archive_of_images(&[("vendor.img", 7)])))
}

/// The claim of the bytes from `at` up to `end` and at most `len` of them, in `ranges` that no
/// download fills there.
pub(crate) fn claim_of_len(ranges: &FilledRanges, at: u64, end: u64, len: NonZeroU64) -> FillClaim {
    match ranges.at(at, end, len).now_or_never() {
        Some(FillAt::Unclaimed(claim)) => claim,
        _ => panic!("the bytes from {at} are not unclaimed"),
    }
}

pub(crate) fn claim(ranges: &FilledRanges, at: u64, end: u64) -> FillClaim {
    claim_of_len(ranges, at, end, ANY_CLAIM_LEN)
}

pub(crate) fn ranged_part(stored: Rc<dyn ByteSource>, layout: StoredLayout) -> StockPart {
    let len = stored.len();
    StockPart::Ranged(PartDownload {
        address: "https://stock.example/firmware.7z".parse().unwrap(),
        len,
        stored_name: STORED_PART.to_string(),
        stored,
        filled: FilledRanges::new(layout, StoredPieces::default()),
        record: Rc::new(RecordInMemory::default().start::<_, StoredPiece>(&len, &[])),
        claim_len: ClaimLen::default(),
    })
}

pub(crate) fn filled_ranges(part: &StockPart) -> &FilledRanges {
    let StockPart::Ranged(download) = part else {
        panic!("only a ranged part is filled");
    };
    &download.filled
}

pub(crate) fn fill_as_downloaded(filled: &FilledRanges, range: &Range<u64>) {
    let mut at = range.start;
    while at < range.end {
        at = match filled
            .at(at, range.end, ANY_CLAIM_LEN)
            .now_or_never()
            .expect("a test has no download in flight")
        {
            FillAt::Filled { end } => end,
            FillAt::Unclaimed(claim) => {
                claim.fill(0, claim.len());
                claim.range().end
            }
        };
    }
}
