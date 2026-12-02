// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

//! How far reads have come into an archive split into parts, past a start in the archive.

use std::cell::Cell;
use std::rc::Rc;

use byte_io::{ByteSource, SourceError, to_len};

/// The bytes of an archive past `start` up to the furthest byte that a read reached, handed to
/// `report` each time they grow.
pub(crate) struct ArchiveReach {
    start: u64,
    reached: Cell<u64>,
    report: Box<dyn Fn(u64)>,
}

impl ArchiveReach {
    pub(crate) fn starting_at(start: u64, report: impl Fn(u64) + 'static) -> Rc<Self> {
        Rc::new(Self {
            start,
            reached: Cell::new(0),
            report: Box::new(report),
        })
    }

    /// The parts of the archive, in their order, with every read of them counted towards this
    /// reach.
    pub(crate) fn counting(
        self: &Rc<Self>,
        parts: &[Rc<dyn ByteSource>],
    ) -> Vec<Rc<dyn ByteSource>> {
        parts
            .iter()
            .scan(0, |part_start, part| {
                let counted: Rc<dyn ByteSource> = Rc::new(CountedPart {
                    part: Rc::clone(part),
                    part_start: *part_start,
                    reach: Rc::clone(self),
                });
                *part_start += part.len();
                Some(counted)
            })
            .collect()
    }

    fn read_up_to(&self, end: u64) {
        let reached = end.saturating_sub(self.start);
        if reached > self.reached.get() {
            self.reached.set(reached);
            (self.report)(reached);
        }
    }
}

/// A part of the archive that starts at `part_start` in the archive.
struct CountedPart {
    part: Rc<dyn ByteSource>,
    part_start: u64,
    reach: Rc<ArchiveReach>,
}

impl CountedPart {
    fn count(&self, offset: u64, len: u64) {
        self.reach.read_up_to(self.part_start + offset + len);
    }
}

impl ByteSource for CountedPart {
    fn len(&self) -> u64 {
        self.part.len()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        self.part.read_at(offset, buf)?;
        self.count(offset, to_len(buf.len()));
        Ok(())
    }

    fn read_up_to(&self, offset: u64, len: u64) -> Result<Vec<u8>, SourceError> {
        let bytes = self.part.read_up_to(offset, len)?;
        self.count(offset, to_len(bytes.len()));
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use byte_io::MemorySource;

    use super::*;

    fn parts() -> Vec<Rc<dyn ByteSource>> {
        vec![
            Rc::new(MemorySource::new(vec![0; 10])),
            Rc::new(MemorySource::new(vec![1; 10])),
        ]
    }

    fn reach_from(start: u64) -> (Rc<ArchiveReach>, Rc<RefCell<Vec<u64>>>) {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let reported = Rc::clone(&reports);
        let reach =
            ArchiveReach::starting_at(start, move |reached| reported.borrow_mut().push(reached));
        (reach, reports)
    }

    #[test]
    fn a_read_of_a_later_part_counts_from_the_start_of_the_archive() {
        let (reach, reports) = reach_from(4);
        let parts = reach.counting(&parts());
        let mut buf = [0; 3];
        parts[0].read_at(2, &mut buf).unwrap();
        let _bytes = parts[1].read_up_to(5, 2).unwrap();
        assert_eq!(*reports.borrow(), [1, 13]);
    }

    #[test]
    fn a_read_behind_the_furthest_byte_or_before_the_start_reports_nothing() {
        let (reach, reports) = reach_from(12);
        let parts = reach.counting(&parts());
        let _before_start = parts[0].read_up_to(0, 10).unwrap();
        let _furthest = parts[1].read_up_to(6, 4).unwrap();
        let _behind = parts[1].read_up_to(2, 3).unwrap();
        assert_eq!(*reports.borrow(), [8]);
    }

    /// A source that delivers only the first half of each read, as a body that ends early does.
    struct HalfDelivered(MemorySource);

    impl ByteSource for HalfDelivered {
        fn len(&self) -> u64 {
            self.0.len()
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
            self.0.read_at(offset, buf)
        }

        fn read_up_to(&self, offset: u64, len: u64) -> Result<Vec<u8>, SourceError> {
            self.0.read_up_to(offset, len / 2)
        }
    }

    #[test]
    fn a_read_that_ends_early_counts_only_the_bytes_it_returned() {
        let (reach, reports) = reach_from(0);
        let parts: Vec<Rc<dyn ByteSource>> = vec![
            Rc::new(MemorySource::new(vec![0; 10])),
            Rc::new(HalfDelivered(MemorySource::new(vec![1; 10]))),
        ];
        let bytes = reach.counting(&parts)[1].read_up_to(2, 8).unwrap();
        assert_eq!((bytes.len(), reports.borrow().clone()), (4, vec![16]));
    }
}
