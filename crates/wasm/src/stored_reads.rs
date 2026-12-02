// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use byte_io::{ByteSource, SourceError, clamp_len, to_len};

use crate::stored_pieces::StoredPieces;

pub(crate) enum StoredRead<T> {
    Done(T),
    Missing(Vec<Range<u64>>),
}

#[derive(Clone, Default)]
pub(crate) struct MissedBytes {
    missed: Rc<RefCell<Vec<Range<u64>>>>,
    part_start: u64,
}

impl MissedBytes {
    pub(crate) fn of_part_from(&self, part_start: u64) -> Self {
        Self {
            missed: Rc::clone(&self.missed),
            part_start,
        }
    }

    pub(crate) fn resolve_read<T, E>(&self, read: Result<T, E>) -> Result<StoredRead<T>, E> {
        let missed = self.missed.take();
        match read {
            Ok(done) => Ok(StoredRead::Done(done)),
            Err(_failure_of_a_missed_read) if !missed.is_empty() => {
                Ok(StoredRead::Missing(merge_ranges(missed)))
            }
            Err(failure) => Err(failure),
        }
    }

    fn record(&self, missing: Vec<Range<u64>>) {
        self.missed.borrow_mut().extend(
            missing
                .into_iter()
                .map(|range| self.part_start + range.start..self.part_start + range.end),
        );
    }
}

pub(crate) fn merge_ranges(mut ranges: Vec<Range<u64>>) -> Vec<Range<u64>> {
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<u64>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

pub(crate) async fn read_in_rounds<T, E>(
    mut read: impl AsyncFnMut() -> Result<StoredRead<T>, E>,
    mut fill: impl AsyncFnMut(Vec<Range<u64>>) -> Result<(), E>,
) -> Result<T, E> {
    loop {
        match read().await? {
            StoredRead::Done(done) => return Ok(done),
            StoredRead::Missing(ranges) => fill(ranges).await?,
        }
    }
}

pub(crate) struct PartiallyStoredPart {
    stored: Rc<dyn ByteSource>,
    len: u64,
    held: StoredPieces,
    missed: MissedBytes,
}

impl PartiallyStoredPart {
    pub(crate) fn new(
        stored: Rc<dyn ByteSource>,
        len: u64,
        held: StoredPieces,
        missed: MissedBytes,
    ) -> Self {
        Self {
            stored,
            len,
            held,
            missed,
        }
    }

    pub(crate) fn missing_from(&self, ranges: &[Range<u64>]) -> Vec<Range<u64>> {
        merge_ranges(
            ranges
                .iter()
                .flat_map(|range| self.held.missing_from(range.clone()))
                .collect(),
        )
    }

    fn stored_places(&self, offset: u64, len: u64) -> Result<Vec<Range<u64>>, SourceError> {
        self.ensure_range(offset, len)?;
        let range = offset..offset + len;
        self.held.stored_places(range.clone()).ok_or_else(|| {
            self.missed.record(self.held.missing_from(range.clone()));
            SourceError::Absent { range }
        })
    }
}

impl ByteSource for PartiallyStoredPart {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        let mut rest = buf;
        for place in self.stored_places(offset, to_len(rest.len()))? {
            let (piece, after) = rest.split_at_mut(clamp_len(place.end - place.start, usize::MAX));
            self.stored.read_at(place.start, piece)?;
            rest = after;
        }
        Ok(())
    }

    fn read_up_to(&self, offset: u64, len: u64) -> Result<Vec<u8>, SourceError> {
        let mut bytes = Vec::new();
        for place in self.stored_places(offset, len)? {
            let wanted = place.end - place.start;
            let piece = self.stored.read_up_to(place.start, wanted)?;
            let complete = to_len(piece.len()) == wanted;
            bytes.extend(piece);
            if !complete {
                break;
            }
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use byte_io::MemorySource;

    use super::*;
    use crate::stored_pieces::StoredPiece;

    fn part_holding(held: &[(Range<u64>, u64)], missed: &MissedBytes) -> PartiallyStoredPart {
        let mut pieces = StoredPieces::default();
        for (part, stored_at) in held {
            pieces.insert(StoredPiece {
                part: part.clone(),
                stored_at: *stored_at,
            });
        }
        PartiallyStoredPart::new(
            Rc::new(MemorySource::new((0..100).collect())),
            1000,
            pieces,
            missed.clone(),
        )
    }

    #[test]
    fn a_read_of_held_bytes_returns_them_from_their_places_in_the_store() {
        let missed = MissedBytes::default();
        let part = part_holding(&[(510..520, 30), (520..530, 0)], &missed);
        let mut read = [0; 6];

        part.read_at(517, &mut read).unwrap();

        assert_eq!(read, [37, 38, 39, 0, 1, 2]);
        assert_eq!(part.read_up_to(518, 4).unwrap(), [38, 39, 0, 1]);
        assert!(matches!(
            missed.resolve_read(Ok::<(), ()>(())),
            Ok(StoredRead::Done(()))
        ));
    }

    #[test]
    fn a_failed_read_over_missing_bytes_resolves_to_every_byte_that_reads_missed() {
        let missed = MissedBytes::default();
        let part = part_holding(&[(10..40, 0), (60..90, 30)], &missed);
        let _first: Result<Vec<u8>, SourceError> = part.read_up_to(0, 95);
        let _second: Result<Vec<u8>, SourceError> = part.read_up_to(35, 30);

        let resolved = missed.resolve_read(Err::<(), _>("failed"));

        assert!(
            matches!(&resolved, Ok(StoredRead::Missing(ranges)) if *ranges == [0..10, 40..60, 90..95])
        );
        assert!(matches!(
            missed.resolve_read(Err::<(), _>("failed")),
            Err("failed")
        ));
    }

    #[test]
    fn the_reads_of_a_part_record_their_misses_from_the_start_of_the_part() {
        let missed = MissedBytes::default();
        let part = part_holding(&[], &missed.of_part_from(1000));
        let _missed: Result<Vec<u8>, SourceError> = part.read_up_to(5, 10);

        let resolved = missed.resolve_read(Err::<(), _>("failed"));

        let missing = 1005..1015;
        assert!(matches!(&resolved, Ok(StoredRead::Missing(ranges)) if *ranges == [missing]));
    }

    #[test]
    fn the_missing_bytes_of_ranges_are_merged() {
        let part = part_holding(&[(10..40, 0)], &MissedBytes::default());

        assert_eq!(part.missing_from(&[0..20, 5..15, 35..50]), [0..10, 40..50]);
    }
}
