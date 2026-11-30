// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::future::poll_fn;
use std::num::NonZeroU64;
use std::ops::Range;
use std::rc::Rc;
use std::task::{Poll, Waker};

use crate::stored_pieces::{StoredPiece, StoredPieces};

/// The bytes of a stock part that its stored file holds, and the bytes that downloads in flight
/// fill, shared by every read of the part, so that each byte is downloaded once.
#[derive(Clone)]
pub(crate) struct FilledRanges(Rc<RefCell<PartFill>>);

struct PartFill {
    held: StoredPieces,
    /// The bytes of each download in flight, from its first byte on.
    claimed: Vec<Range<u64>>,
    layout: StoredLayout,
    waiting: Vec<Waker>,
}

#[derive(Clone, Copy)]
pub(crate) enum StoredLayout {
    AtPartOffsets,
    InArrivalOrder { end: u64 },
}

impl StoredLayout {
    pub(crate) fn created_len(self, part_len: u64) -> u64 {
        match self {
            Self::AtPartOffsets => part_len,
            Self::InArrivalOrder { end } => end,
        }
    }

    /// The layout of a kept stored file of `stored_len` bytes that holds `held` of a part of
    /// `part_len` bytes, unless the file cannot hold them.
    pub(crate) fn kept(self, stored_len: u64, part_len: u64, held: &StoredPieces) -> Option<Self> {
        let fits = held.part_end() <= part_len && held.stored_end() <= stored_len;
        match self {
            Self::AtPartOffsets => {
                (fits && stored_len == part_len && held.lie_at_part_offsets()).then_some(self)
            }
            Self::InArrivalOrder { .. } => fits.then_some(Self::InArrivalOrder { end: stored_len }),
        }
    }

    fn place(&mut self, claim: &Range<u64>) -> u64 {
        match self {
            Self::AtPartOffsets => claim.start,
            Self::InArrivalOrder { end } => {
                let stored_at = *end;
                *end += claim.end - claim.start;
                stored_at
            }
        }
    }
}

/// What the bytes of a part from an offset are.
pub(crate) enum FillAt {
    /// The stored file holds the bytes up to `end`.
    Filled { end: u64 },
    /// No download fills the bytes of the claim, which the caller downloads.
    Unclaimed(FillClaim),
}

/// The bytes of a part that one download fills. Others wait for them until the claim is dropped.
pub(crate) struct FillClaim {
    ranges: FilledRanges,
    range: Range<u64>,
    stored_at: u64,
}

impl FilledRanges {
    pub(crate) fn new(layout: StoredLayout, held: StoredPieces) -> Self {
        Self(Rc::new(RefCell::new(PartFill {
            held,
            claimed: Vec::new(),
            layout,
            waiting: Vec::new(),
        })))
    }

    /// What the bytes from `at` up to `end` are, once no download in flight fills the byte at
    /// `at`. Up to `longest_claim_len` bytes that no download fills are claimed for the caller, so
    /// that the readers of the bytes after them claim their own.
    pub(crate) async fn at(&self, at: u64, end: u64, longest_claim_len: NonZeroU64) -> FillAt {
        poll_fn(|context| {
            let mut fill = self.0.borrow_mut();
            if let Some(filled) = fill.held.piece_at(at) {
                return Poll::Ready(FillAt::Filled {
                    end: filled.part.end.min(end),
                });
            }
            if fill.claimed.iter().any(|claimed| claimed.contains(&at)) {
                fill.waiting.push(context.waker().clone());
                return Poll::Pending;
            }
            let unclaimed_end = fill
                .held
                .missing_from(at..end)
                .first()
                .map_or(end, |missing| missing.end);
            let unclaimed_end = fill
                .claimed
                .iter()
                .map(|range| range.start)
                .filter(|&start| start > at)
                .fold(unclaimed_end, u64::min)
                .min(at.saturating_add(longest_claim_len.get()));
            let range = at..unclaimed_end;
            fill.claimed.push(range.clone());
            let stored_at = fill.layout.place(&range);
            Poll::Ready(FillAt::Unclaimed(FillClaim {
                ranges: self.clone(),
                range,
                stored_at,
            }))
        })
        .await
    }

    pub(crate) fn held(&self) -> StoredPieces {
        self.0.borrow().held.clone()
    }

    fn fill(&self, piece: StoredPiece) {
        let mut fill = self.0.borrow_mut();
        fill.held.insert(piece);
        fill.wake_waiting();
    }
}

impl PartFill {
    fn wake_waiting(&mut self) {
        self.waiting.drain(..).for_each(Waker::wake);
    }
}

impl FillClaim {
    pub(crate) fn range(&self) -> Range<u64> {
        self.range.clone()
    }

    pub(crate) fn stored_at(&self) -> u64 {
        self.stored_at
    }

    pub(crate) fn len(&self) -> u64 {
        self.range.end - self.range.start
    }

    /// Records that the stored file holds the `len` bytes of the claim from `start` on, as
    /// offsets from the first byte of the claim.
    pub(crate) fn fill(&self, start: u64, len: u64) {
        let from = self.range.start + start;
        self.ranges.fill(StoredPiece {
            part: from..from + len,
            stored_at: self.stored_at + start,
        });
    }
}

impl Drop for FillClaim {
    fn drop(&mut self) {
        let mut fill = self.ranges.0.borrow_mut();
        fill.claimed.retain(|claimed| *claimed != self.range);
        fill.wake_waiting();
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;
    use crate::stock_part_doubles::{ANY_CLAIM_LEN, claim, claim_of_len};

    fn ranges(layout: StoredLayout) -> FilledRanges {
        FilledRanges::new(layout, StoredPieces::default())
    }

    #[test]
    fn a_read_takes_filled_bytes_waits_for_claimed_ones_and_claims_the_rest() {
        let ranges = ranges(StoredLayout::AtPartOffsets);
        let first = claim(&ranges, 0, 100);
        first.fill(0, 40);

        assert!(matches!(
            ranges.at(10, 100, ANY_CLAIM_LEN).now_or_never(),
            Some(FillAt::Filled { end: 40 })
        ));
        assert!(ranges.at(40, 100, ANY_CLAIM_LEN).now_or_never().is_none());

        drop(first);
        let rest = claim(&ranges, 40, 100);
        assert_eq!(rest.range(), 40..100);
    }

    #[test]
    fn a_claim_ends_where_bytes_that_others_fill_or_filled_start() {
        let ranges = ranges(StoredLayout::AtPartOffsets);
        let later = claim(&ranges, 60, 100);
        later.fill(0, 10);
        assert_eq!(claim(&ranges, 0, 100).range(), 0..60);
        drop(later);
        assert_eq!(claim(&ranges, 70, 100).range(), 70..100);
    }

    #[test]
    fn a_claim_takes_at_most_the_longest_claim_len_and_the_bytes_after_it_are_claimed_without_a_wait()
     {
        let ranges = ranges(StoredLayout::AtPartOffsets);
        let first = claim_of_len(&ranges, 0, 100, NonZeroU64::new(30).unwrap());
        assert_eq!(first.range(), 0..30);
        assert_eq!(claim(&ranges, 30, 100).range(), 30..100);
    }

    #[test]
    fn filled_bytes_that_meet_join_into_one_range() {
        let ranges = ranges(StoredLayout::AtPartOffsets);
        let whole = claim(&ranges, 0, 30);
        whole.fill(20, 10);
        whole.fill(0, 10);
        whole.fill(10, 10);
        assert!(matches!(
            ranges.at(0, 100, ANY_CLAIM_LEN).now_or_never(),
            Some(FillAt::Filled { end: 30 })
        ));
    }

    #[test]
    fn claims_in_arrival_order_are_stored_one_after_another() {
        let ranges = ranges(StoredLayout::InArrivalOrder { end: 0 });
        let late = claim(&ranges, 900, 1000);
        let early = claim(&ranges, 100, 150);
        early.fill(0, 50);
        late.fill(0, 100);

        assert_eq!((late.stored_at(), early.stored_at()), (0, 100));
        let (early_place, late_place) = (120..130, 50..60);
        assert_eq!(
            ranges.held().stored_places(120..130),
            Some(vec![early_place])
        );
        assert_eq!(
            ranges.held().stored_places(950..960),
            Some(vec![late_place])
        );
    }
}
