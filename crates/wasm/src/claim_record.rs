// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use crate::filled_ranges::FillClaim;
use crate::kept_stores::StoreRecord;
use crate::release_files_failure::ReleaseFilesError;
use crate::stored_pieces::StoredPiece;

/// The most lines that the bytes of a part give its record while downloads fill them, besides the
/// line at the end of each download, so that a stopped run loses at most this share of a part. A
/// product choice.
const RECORD_LINES_PER_PART: u64 = 100;

/// The record of a stored part, as a download fills the bytes of one claim.
pub(crate) struct ClaimRecord {
    record: Rc<StoreRecord<StoredPiece>>,
    start: u64,
    stored_at: u64,
    recorded: u64,
    step: u64,
}

impl ClaimRecord {
    pub(crate) fn new(
        record: Rc<StoreRecord<StoredPiece>>,
        claim: &FillClaim,
        part_len: u64,
    ) -> Self {
        Self {
            record,
            start: claim.range().start,
            stored_at: claim.stored_at(),
            recorded: 0,
            step: part_len.div_ceil(RECORD_LINES_PER_PART),
        }
    }

    /// Records the first `written` bytes of the claim once they are a step more than the record
    /// lists.
    pub(crate) fn record_written(&mut self, written: u64) -> Result<(), ReleaseFilesError> {
        if written < self.recorded + self.step {
            return Ok(());
        }
        self.record_up_to(written)
    }

    pub(crate) fn record_up_to(&mut self, len: u64) -> Result<(), ReleaseFilesError> {
        if len <= self.recorded {
            return Ok(());
        }
        self.record.append(&StoredPiece {
            part: self.start + self.recorded..self.start + len,
            stored_at: self.stored_at + self.recorded,
        })?;
        self.recorded = len;
        Ok(())
    }
}
