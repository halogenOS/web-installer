// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::future::poll_fn;
use std::iter;
use std::ops::Range;
use std::rc::Rc;
use std::task::{Poll, Waker};

/// The bytes of a stock part that its stored file holds, and the bytes that downloads in flight
/// fill, shared by every read of the part, so that each byte is downloaded once.
#[derive(Clone, Default)]
pub(crate) struct FilledRanges(Rc<RefCell<PartFill>>);

#[derive(Default)]
struct PartFill {
    /// In ascending order, none touching another.
    filled: Vec<Range<u64>>,
    /// The bytes of each download in flight, from its first byte on.
    claimed: Vec<Range<u64>>,
    waiting: Vec<Waker>,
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
}

impl FilledRanges {
    /// What the bytes from `at` up to `end` are, once no download in flight fills the byte at
    /// `at`. Bytes that no download fills are claimed for the caller.
    pub(crate) async fn at(&self, at: u64, end: u64) -> FillAt {
        poll_fn(|context| {
            let mut fill = self.0.borrow_mut();
            if let Some(filled) = fill.filled.iter().find(|filled| filled.contains(&at)) {
                return Poll::Ready(FillAt::Filled {
                    end: filled.end.min(end),
                });
            }
            if fill.claimed.iter().any(|claimed| claimed.contains(&at)) {
                fill.waiting.push(context.waker().clone());
                return Poll::Pending;
            }
            let unclaimed_end = fill
                .filled
                .iter()
                .chain(&fill.claimed)
                .map(|range| range.start)
                .filter(|&start| start > at)
                .fold(end, u64::min);
            fill.claimed.push(at..unclaimed_end);
            Poll::Ready(FillAt::Unclaimed(FillClaim {
                ranges: self.clone(),
                range: at..unclaimed_end,
            }))
        })
        .await
    }

    fn fill(&self, range: Range<u64>) {
        let mut fill = self.0.borrow_mut();
        let (before, rest): (Vec<_>, Vec<_>) = fill
            .filled
            .drain(..)
            .partition(|filled| filled.end < range.start);
        let (joined, after): (Vec<_>, Vec<_>) = rest
            .into_iter()
            .partition(|filled| filled.start <= range.end);
        let start = joined
            .iter()
            .map(|filled| filled.start)
            .fold(range.start, u64::min);
        let end = joined
            .iter()
            .map(|filled| filled.end)
            .fold(range.end, u64::max);
        fill.filled = before
            .into_iter()
            .chain(iter::once(start..end))
            .chain(after)
            .collect();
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

    pub(crate) fn len(&self) -> u64 {
        self.range.end - self.range.start
    }

    /// Records that the stored file holds the `len` bytes of the claim from `start` on, as
    /// offsets from the first byte of the claim.
    pub(crate) fn fill(&self, start: u64, len: u64) {
        let from = self.range.start + start;
        self.ranges.fill(from..from + len);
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

    fn claim(ranges: &FilledRanges, at: u64, end: u64) -> FillClaim {
        match ranges.at(at, end).now_or_never() {
            Some(FillAt::Unclaimed(claim)) => claim,
            _ => panic!("the bytes from {at} are not unclaimed"),
        }
    }

    #[test]
    fn a_read_takes_filled_bytes_waits_for_claimed_ones_and_claims_the_rest() {
        let ranges = FilledRanges::default();
        let first = claim(&ranges, 0, 100);
        first.fill(0, 40);

        assert!(matches!(
            ranges.at(10, 100).now_or_never(),
            Some(FillAt::Filled { end: 40 })
        ));
        assert!(ranges.at(40, 100).now_or_never().is_none());

        drop(first);
        let rest = claim(&ranges, 40, 100);
        assert_eq!(rest.range(), 40..100);
    }

    #[test]
    fn a_claim_ends_where_bytes_that_others_fill_or_filled_start() {
        let ranges = FilledRanges::default();
        let later = claim(&ranges, 60, 100);
        later.fill(0, 10);
        assert_eq!(claim(&ranges, 0, 100).range(), 0..60);
        drop(later);
        assert_eq!(claim(&ranges, 70, 100).range(), 70..100);
    }

    #[test]
    fn filled_bytes_that_meet_join_into_one_range() {
        let ranges = FilledRanges::default();
        let whole = claim(&ranges, 0, 30);
        whole.fill(20, 10);
        whole.fill(0, 10);
        whole.fill(10, 10);
        assert!(matches!(
            ranges.at(0, 100).now_or_never(),
            Some(FillAt::Filled { end: 30 })
        ));
    }
}
