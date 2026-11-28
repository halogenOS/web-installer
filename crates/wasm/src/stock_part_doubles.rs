// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::Cursor;
use std::ops::Range;
use std::rc::Rc;

use byte_io::{ByteSource, MemorySource};
use futures_util::FutureExt;
use release::SourceIndex;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};

use crate::filled_ranges::{FillAt, FilledRanges, StoredLayout};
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

pub(crate) fn archive_bytes() -> Rc<dyn ByteSource> {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    let _entries = writer
        .push_archive_entries(
            vec![ArchiveEntry::new_file("vendor.img")],
            vec![SourceReader::new(&[7; 4096][..])],
        )
        .unwrap();
    Rc::new(MemorySource::new(writer.finish().unwrap().into_inner()))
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
            .at(at, range.end)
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
