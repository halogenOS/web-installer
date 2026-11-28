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
    walk: Option<WalkOverRange>,
    failure: Option<ReleaseFilesError>,
    record: ClaimRecord,
}

struct WalkOverRange {
    walk: Rc<RefCell<ForwardWalk>>,
    at_start: ForwardWalk,
}

pub(crate) enum RangeEnd {
    Complete,
    EndedEarly { received: u64 },
}

#[wasm_bindgen]
impl RangeArrival {
    pub fn restart(&self) {
        let mut count = self.0.borrow_mut();
        count.taken = 0;
        count.failure = None;
        count.arrival.restart();
        if let Some(walk) = &count.walk {
            *walk.walk.borrow_mut() = walk.at_start.clone();
        }
    }

    /// Takes the bytes of `piece` that the range needs, which the page then writes. The page wrote
    /// every piece taken before.
    #[must_use]
    pub fn take(&self, piece: &[u8]) -> usize {
        let count = &mut *self.0.borrow_mut();
        if let Err(failure) = count.record.record_written(count.taken) {
            count.failure = Some(failure);
            return 0;
        }
        let piece = &piece[..clamp_len(count.claim.len() - count.taken, piece.len())];
        let taken = match &count.walk {
            Some(walk) => walk
                .walk
                .borrow_mut()
                .take(piece)
                .map_err(ReleaseFilesError::from),
            None => Ok(piece.len()),
        };
        let taken = taken.unwrap_or_else(|failure| {
            count.failure = Some(failure);
            0
        });
        let taken_len = to_len(taken);
        count.claim.fill(count.taken, taken_len);
        count.taken += taken_len;
        count.arrival.add(taken_len);
        taken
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
            walk: walk.map(|walk| WalkOverRange {
                at_start: walk.borrow().clone(),
                walk: Rc::clone(walk),
            }),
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
        let walked = count
            .walk
            .as_ref()
            .is_some_and(|walk| walk.walk.borrow().is_complete());
        Ok(if walked || count.taken == count.claim.len() {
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
    use futures_util::FutureExt;

    use super::*;
    use crate::arrived_bytes::ArrivedBytes;
    use crate::filled_ranges::{FillAt, FilledRanges, StoredLayout};
    use crate::record_doubles::RecordInMemory;
    use crate::stored_pieces::{StoredPiece, StoredPieces};

    const HEADER: u64 = 1;
    const CLAIM_START: u64 = 100;
    /// A part whose record takes a line every 20 bytes.
    const PART_LEN: u64 = 2000;

    #[test]
    fn each_line_lists_only_bytes_taken_before_it_and_the_lines_join_without_gaps() {
        let record = RecordInMemory::default();
        let ranges = FilledRanges::new(StoredLayout::AtPartOffsets, StoredPieces::default());
        let Some(FillAt::Unclaimed(claim)) = ranges.at(CLAIM_START, 1100).now_or_never() else {
            panic!("a part that holds no bytes claims them");
        };
        let claim_record = ClaimRecord::new(Rc::new(record.start(&HEADER, &[])), &claim, PART_LEN);
        let arrived = ArrivedBytes::start(0, 1000, |_| {});
        let arrival = RangeArrival::new(claim, arrived.file(1000), None, claim_record);

        let mut written_before = 0;
        for takes in [3, 5] {
            arrival.restart();
            let mut taken_before = 0;
            for _ in 0..takes {
                let taken = arrival.take(&[7; 15]);
                let lines: Vec<StoredPiece> = record.lines(&HEADER);
                assert!(
                    lines
                        .iter()
                        .all(|line| line.part.end <= CLAIM_START + written_before),
                    "{lines:?} after {written_before} bytes"
                );
                taken_before += to_len(taken);
                written_before = written_before.max(taken_before);
            }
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
}
