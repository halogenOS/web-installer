// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::rc::Rc;

use byte_io::{clamp_len, to_len};
use image_archive::ForwardWalk;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::arrived_bytes::FileArrival;
use crate::claim_record::ClaimRecord;
use crate::filled_ranges::FillClaim;
use crate::release_files_failure::ReleaseFilesError;

#[wasm_bindgen]
pub struct RangeArrival(Rc<RefCell<RangeCount>>);

struct RangeCount {
    claim: FillClaim,
    taken: u64,
    arrival: FileArrival,
    walk: Option<Rc<RefCell<ForwardWalk>>>,
    failure: Option<ReleaseFilesError>,
    record: ClaimRecord,
}

pub(crate) enum RangeEnd {
    Complete,
    EndedEarly { received: u64 },
}

#[wasm_bindgen]
impl RangeArrival {
    /// Takes the bytes of `piece` that belong to the claim, which the page then writes, also those
    /// that the walk does not need, so that no later read asks for them again. The page wrote every
    /// piece taken before, and a new attempt asks only for the bytes after them. The page stops
    /// reading at the end of the range it asked for, and the claim ends there too, so that a piece
    /// past it, from a host that sent more, never reaches the record.
    #[must_use]
    pub fn take(&self, piece: &[u8]) -> usize {
        let count = &mut *self.0.borrow_mut();
        if let Err(failure) = count.record.record_written(count.taken) {
            count.failure = Some(failure);
            return 0;
        }
        let in_claim = &piece[..clamp_len(count.claim.len() - count.taken, piece.len())];
        if let Err(failure) = count.hand_to_walk(in_claim) {
            count.failure = Some(failure);
            return 0;
        }
        let taken_len = to_len(in_claim.len());
        count.claim.fill(count.taken, taken_len);
        count.taken += taken_len;
        count.arrival.add(taken_len);
        in_claim.len()
    }
}

impl RangeCount {
    /// Hands the walk, where the range has one, the bytes of `piece` that it needs.
    fn hand_to_walk(&self, piece: &[u8]) -> Result<(), ReleaseFilesError> {
        if let Some(walk) = &self.walk {
            let _walked: usize = walk.borrow_mut().take(piece)?;
        }
        Ok(())
    }
}

impl RangeArrival {
    pub(crate) fn new(
        claim: FillClaim,
        arrival: FileArrival,
        walk: Option<&Rc<RefCell<ForwardWalk>>>,
        record: ClaimRecord,
    ) -> Self {
        Self(Rc::new(RefCell::new(RangeCount {
            claim,
            taken: 0,
            arrival,
            walk: walk.map(Rc::clone),
            failure: None,
            record,
        })))
    }

    pub(crate) fn share(&self) -> Self {
        Self(Rc::clone(&self.0))
    }

    pub(crate) fn record_taken(&self) -> Result<(), ReleaseFilesError> {
        let count = &mut *self.0.borrow_mut();
        count.record.record_up_to(count.taken)
    }

    pub(crate) fn end(&self) -> Result<RangeEnd, ReleaseFilesError> {
        let mut count = self.0.borrow_mut();
        if let Some(failure) = count.failure.take() {
            return Err(failure);
        }
        Ok(if count.taken == count.claim.len() {
            RangeEnd::Complete
        } else {
            RangeEnd::EndedEarly {
                received: count.taken,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use byte_io::{ByteSource, MemorySource, SourceCursor};
    use image_archive::{ImageArchive, ImageRanges};

    use super::*;
    use crate::arrived_bytes::ArrivedBytes;
    use crate::filled_ranges::{FilledRanges, StoredLayout};
    use crate::record_doubles::RecordInMemory;
    use crate::stock_part_doubles::{archive_of_images, claim};
    use crate::stored_pieces::{StoredPiece, StoredPieces};

    const HEADER: u64 = 1;
    const CLAIM_START: u64 = 100;
    /// A part whose record takes a line every 20 bytes.
    const PART_LEN: u64 = 2000;

    /// Pieces of 15 bytes, three from a body that broke and two from the attempt that asked for the
    /// rest.
    const PIECES_BEFORE_AND_AFTER_A_RETRY: usize = 5;

    #[test]
    fn a_body_that_broke_and_its_retry_leave_lines_of_only_written_bytes_that_join_at_the_resume() {
        let record = RecordInMemory::default();
        let ranges = FilledRanges::new(StoredLayout::AtPartOffsets, StoredPieces::default());
        let claim = claim(&ranges, CLAIM_START, 1100);
        let claim_record = ClaimRecord::new(Rc::new(record.start(&HEADER, &[])), &claim, PART_LEN);
        let arrived = ArrivedBytes::start(0, 1000, |_| {});
        let arrival = RangeArrival::new(claim, arrived.file(1000), None, claim_record);

        let mut written_before = 0;
        for _ in 0..PIECES_BEFORE_AND_AFTER_A_RETRY {
            let taken = arrival.take(&[7; 15]);
            let lines: Vec<StoredPiece> = record.lines(&HEADER);
            assert!(
                lines
                    .iter()
                    .all(|line| line.part.end <= CLAIM_START + written_before),
                "{lines:?} after {written_before} bytes"
            );
            written_before += to_len(taken);
        }
        arrival.record_taken().unwrap();

        let lines: Vec<StoredPiece> = record.lines(&HEADER);
        assert_eq!(
            lines
                .iter()
                .map(|line| line.part.clone())
                .collect::<Vec<_>>(),
            [100..130, 130..160, 160..175]
        );
        assert!(lines.iter().all(|line| line.stored_at == line.part.start));
    }

    #[test]
    fn a_range_takes_every_byte_of_its_claim_also_after_the_walk_has_every_byte_it_needs() {
        let archive = archive_of_images(&[("vendor.img", 7), ("system.img", 9)]);
        let part: Rc<dyn ByteSource> = Rc::new(MemorySource::new(archive.clone()));
        let opened = ImageArchive::open(vec![SourceCursor::new(part)]).unwrap();
        let Ok(ImageRanges::FromBlockStart(walk)) = opened.image_ranges("vendor") else {
            panic!("an image before the end of its block is read from the block start");
        };
        let claimed = walk.range().start..to_len(archive.len());
        let walk = Rc::new(RefCell::new(walk));
        let ranges = FilledRanges::new(StoredLayout::AtPartOffsets, StoredPieces::default());
        let claim = claim(&ranges, claimed.start, claimed.end);
        let record = RecordInMemory::default();
        let claim_record =
            ClaimRecord::new(Rc::new(record.start(&HEADER, &[])), &claim, claimed.end);
        let arrived = ArrivedBytes::start(0, claimed.end, |_| {});
        let arrival =
            RangeArrival::new(claim, arrived.file(claimed.end), Some(&walk), claim_record);
        let sent = &archive[clamp_len(claimed.start, usize::MAX)..];

        assert_eq!(arrival.take(sent), sent.len());
        assert!(walk.borrow().is_complete());
        assert!(matches!(arrival.end(), Ok(RangeEnd::Complete)));
        assert_eq!(ranges.held().missing_from(claimed), []);
    }
}
