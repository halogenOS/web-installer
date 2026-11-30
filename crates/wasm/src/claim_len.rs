// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::Cell;
use std::num::NonZeroU64;
use std::time::Duration;

/// The length of the first claim of a part, and the shortest claim, short so that the speed is
/// measured after little transfer. A product choice.
const FIRST_LEN: NonZeroU64 = NonZeroU64::new(1 << 16).expect("2^16 is above 0");

/// The time that the bytes of a claim take at the speed measured last, which bounds what a cut of
/// the page loses per reader and keeps the round trip of the next request small against the
/// transfer. A product choice.
const CLAIM_TIME: Duration = Duration::from_secs(2);

/// How many times longer than the claim before a claim may get, so that one transfer that a
/// coarse clock measured too short does not size the next claim far beyond the speed. A product
/// choice.
const GROWTH_PER_CLAIM: NonZeroU64 = NonZeroU64::new(4).expect("4 is above 0");

/// The longest claim, which bounds the bytes that a claim stores past those its reader needs. A
/// product choice.
const LONGEST_LEN: NonZeroU64 = NonZeroU64::new(1 << 26).expect("2^26 is above 0");

/// The length of the ranges that the reads of a stock part claim, which follows the speed at which
/// the bytes of its claims arrive.
pub(crate) struct ClaimLen(Cell<NonZeroU64>);

impl Default for ClaimLen {
    fn default() -> Self {
        Self(Cell::new(FIRST_LEN))
    }
}

impl ClaimLen {
    pub(crate) fn get(&self) -> NonZeroU64 {
        self.0.get()
    }

    /// Follows the speed of `bytes` that arrived in `elapsed`. A time of zero, which a coarse clock
    /// measures for a short transfer, says nothing of the speed and leaves the length as it is.
    pub(crate) fn follow(&self, bytes: u64, elapsed: Duration) {
        if elapsed.is_zero() {
            return;
        }
        let at_speed = u128::from(bytes) * CLAIM_TIME.as_nanos() / elapsed.as_nanos();
        let at_speed =
            NonZeroU64::new(u64::try_from(at_speed).unwrap_or(u64::MAX)).unwrap_or(NonZeroU64::MIN);
        let len = at_speed
            .min(self.get().saturating_mul(GROWTH_PER_CLAIM))
            .clamp(FIRST_LEN, LONGEST_LEN);
        self.0.set(len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE_SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn a_transfer_that_the_clock_measured_as_no_time_leaves_the_length() {
        let len = ClaimLen::default();
        len.follow(FIRST_LEN.get(), Duration::ZERO);
        assert_eq!(len.get(), FIRST_LEN);
    }

    #[test]
    fn a_claim_takes_the_bytes_that_arrive_in_the_claim_time_at_the_measured_speed() {
        let len = ClaimLen::default();
        let per_second = FIRST_LEN.get() * 3 / 2;
        len.follow(per_second, ONE_SECOND);
        assert_eq!(len.get().get(), per_second * 2);
    }

    #[test]
    fn a_claim_grows_at_most_by_the_growth_per_claim_however_fast_the_transfer_seemed() {
        let len = ClaimLen::default();
        len.follow(FIRST_LEN.get(), Duration::from_nanos(1));
        assert_eq!(len.get(), FIRST_LEN.saturating_mul(GROWTH_PER_CLAIM));
    }

    #[test]
    fn a_claim_stays_between_the_first_length_and_the_longest_length() {
        let len = ClaimLen::default();
        for _ in 0..64 {
            len.follow(LONGEST_LEN.get(), Duration::from_nanos(1));
        }
        assert_eq!(len.get(), LONGEST_LEN);
        len.follow(1, ONE_SECOND * 60);
        assert_eq!(len.get(), FIRST_LEN);
    }
}
