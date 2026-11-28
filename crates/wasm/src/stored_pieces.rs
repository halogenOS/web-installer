// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt::{self, Display, Formatter};
use std::iter;
use std::ops::Range;

use serde::{Deserialize, Serialize};
use tsify::Tsify;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredPiece {
    pub(crate) part: Range<u64>,
    pub(crate) stored_at: u64,
}

impl StoredPiece {
    fn stored_shift(&self) -> i128 {
        i128::from(self.stored_at) - i128::from(self.part.start)
    }

    fn joins(&self, other: &Self) -> bool {
        self.stored_shift() == other.stored_shift()
            && self.part.start <= other.part.end
            && other.part.start <= self.part.end
    }

    fn joined(self, other: &Self) -> Self {
        Self {
            part: self.part.start.min(other.part.start)..self.part.end.max(other.part.end),
            stored_at: self.stored_at.min(other.stored_at),
        }
    }

    fn stored_offset(&self, offset: u64) -> u64 {
        self.stored_at + (offset - self.part.start)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, Tsify)]
#[serde(try_from = "Vec<StoredPiece>")]
pub(crate) struct StoredPieces(Vec<StoredPiece>);

#[derive(Debug)]
pub(crate) enum StoredPiecesRefused {
    Empty {
        part: Range<u64>,
    },
    OutOfOrder {
        first: Range<u64>,
        second: Range<u64>,
    },
}

impl Display for StoredPiecesRefused {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty { part } => {
                write!(
                    f,
                    "the stored piece {}..{} holds no bytes",
                    part.start, part.end
                )
            }
            Self::OutOfOrder { first, second } => write!(
                f,
                "the stored piece {}..{} does not end before the next one, {}..{}",
                first.start, first.end, second.start, second.end
            ),
        }
    }
}

impl TryFrom<Vec<StoredPiece>> for StoredPieces {
    type Error = StoredPiecesRefused;

    fn try_from(pieces: Vec<StoredPiece>) -> Result<Self, StoredPiecesRefused> {
        if let Some(empty) = pieces.iter().find(|piece| piece.part.is_empty()) {
            return Err(StoredPiecesRefused::Empty {
                part: empty.part.clone(),
            });
        }
        if let Some([first, second]) = pieces
            .windows(2)
            .find(|pair| pair[0].part.end > pair[1].part.start)
        {
            return Err(StoredPiecesRefused::OutOfOrder {
                first: first.part.clone(),
                second: second.part.clone(),
            });
        }
        Ok(Self(pieces))
    }
}

impl StoredPieces {
    /// The pieces that a record lists in the order in which their downloads ended, joined where
    /// they continue each other.
    pub(crate) fn joined_from_record(
        mut pieces: Vec<StoredPiece>,
    ) -> Result<Self, StoredPiecesRefused> {
        pieces.sort_by_key(|piece| piece.part.start);
        let Self(apart) = Self::try_from(pieces)?;
        Ok(Self(apart.into_iter().fold(
            Vec::new(),
            |mut joined, piece| {
                match joined.pop() {
                    Some(last) if last.joins(&piece) => joined.push(last.joined(&piece)),
                    Some(last) => joined.extend([last, piece]),
                    None => joined.push(piece),
                }
                joined
            },
        )))
    }

    pub(crate) fn whole(len: u64) -> Self {
        Self(
            iter::once(StoredPiece {
                part: 0..len,
                stored_at: 0,
            })
            .filter(|piece| !piece.part.is_empty())
            .collect(),
        )
    }

    pub(crate) fn pieces(&self) -> &[StoredPiece] {
        &self.0
    }

    pub(crate) fn part_end(&self) -> u64 {
        self.0.last().map_or(0, |piece| piece.part.end)
    }

    pub(crate) fn stored_end(&self) -> u64 {
        self.0
            .iter()
            .map(|piece| piece.stored_offset(piece.part.end))
            .max()
            .unwrap_or(0)
    }

    pub(crate) fn lie_at_part_offsets(&self) -> bool {
        self.0
            .iter()
            .all(|piece| piece.stored_at == piece.part.start)
    }

    pub(crate) fn piece_at(&self, offset: u64) -> Option<&StoredPiece> {
        let after = self.0.partition_point(|piece| piece.part.end <= offset);
        self.0
            .get(after)
            .filter(|piece| piece.part.contains(&offset))
    }

    pub(crate) fn missing_from(&self, range: Range<u64>) -> Vec<Range<u64>> {
        let mut missing = Vec::new();
        let mut at = range.start;
        let first = self.0.partition_point(|piece| piece.part.end <= at);
        for piece in self.0[first..]
            .iter()
            .take_while(|piece| piece.part.start < range.end)
        {
            if piece.part.start > at {
                missing.push(at..piece.part.start);
            }
            at = piece.part.end;
        }
        if at < range.end {
            missing.push(at..range.end);
        }
        missing
    }

    pub(crate) fn stored_places(&self, range: Range<u64>) -> Option<Vec<Range<u64>>> {
        let mut places = Vec::new();
        let mut at = range.start;
        while at < range.end {
            let piece = self.piece_at(at)?;
            let end = piece.part.end.min(range.end);
            places.push(piece.stored_offset(at)..piece.stored_offset(end));
            at = end;
        }
        Some(places)
    }

    pub(crate) fn insert(&mut self, piece: StoredPiece) {
        let (joined, mut kept): (StoredPiece, Vec<StoredPiece>) =
            self.0
                .drain(..)
                .fold((piece, Vec::new()), |(joined, mut kept), held| {
                    if held.joins(&joined) {
                        (joined.joined(&held), kept)
                    } else {
                        kept.push(held);
                        (joined, kept)
                    }
                });
        let at = kept.partition_point(|held| held.part.start < joined.part.start);
        kept.insert(at, joined);
        self.0 = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(part: Range<u64>, stored_at: u64) -> StoredPiece {
        StoredPiece { part, stored_at }
    }

    fn pieces(held: &[(Range<u64>, u64)]) -> StoredPieces {
        let mut pieces = StoredPieces::default();
        for (part, stored_at) in held {
            pieces.insert(piece(part.clone(), *stored_at));
        }
        pieces
    }

    #[test]
    fn pieces_that_continue_each_other_in_part_and_store_join() {
        let held = pieces(&[
            (20..30, 10),
            (0..10, 0),
            (10..20, 100),
            (30..40, 20),
            (25..35, 15),
        ]);

        assert_eq!(
            held.0,
            [piece(0..10, 0), piece(10..20, 100), piece(20..40, 10)]
        );
    }

    #[test]
    fn the_missing_bytes_of_a_range_are_those_outside_every_piece() {
        let held = pieces(&[(10..40, 0), (60..90, 30)]);

        assert_eq!(held.missing_from(0..95), [0..10, 40..60, 90..95]);
        assert_eq!(held.missing_from(20..30), []);
        let gap = 40..60;
        assert_eq!(held.missing_from(35..70), [gap]);
    }

    #[test]
    fn a_range_over_several_pieces_is_read_from_the_place_of_each() {
        let held = pieces(&[(10..20, 50), (20..40, 0)]);

        assert_eq!(held.stored_places(15..25), Some(vec![55..60, 0..5]));
        assert_eq!(held.stored_places(35..45), None);
    }

    #[test]
    fn pieces_out_of_order_or_empty_are_refused_where_they_arrive() {
        assert!(StoredPieces::try_from(vec![piece(0..10, 0), piece(10..20, 30)]).is_ok());
        assert!(matches!(
            StoredPieces::try_from(vec![piece(10..20, 0), piece(0..10, 10)]),
            Err(StoredPiecesRefused::OutOfOrder { .. })
        ));
        assert!(matches!(
            StoredPieces::try_from(vec![piece(0..10, 0), piece(5..20, 10)]),
            Err(StoredPiecesRefused::OutOfOrder { .. })
        ));
        assert!(matches!(
            StoredPieces::try_from(vec![piece(5..5, 0)]),
            Err(StoredPiecesRefused::Empty { .. })
        ));
    }
}
