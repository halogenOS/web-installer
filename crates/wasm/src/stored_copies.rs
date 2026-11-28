// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use byte_io::{ByteSource, SliceSource, SourceBody};
use sha256::RunningDigest;

use crate::page::Storage;
use crate::release_files_failure::ReleaseFilesError;
use crate::stored_files::{Destination, StoredFileUnreadable, StoredName, copy_to_stored_file};

/// Whether the bytes that a copy took from a stored file of an earlier run are the listed file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyCheck {
    Listed,
    Differs,
}

/// Copies the `to.size` bytes at `offset` of the stored file `from` to the place of `to`, and
/// checks them against the SHA-256 that `to` lists.
pub(crate) fn copy_stored_file(
    storage: &Storage,
    from: StoredName<'_>,
    offset: u64,
    to: &Destination<'_>,
) -> Result<CopyCheck, ReleaseFilesError> {
    let name = from.to_string();
    let unreadable = |source| {
        ReleaseFilesError::from(StoredFileUnreadable {
            name: name.clone(),
            source,
        })
    };
    let stored: Rc<dyn ByteSource> = Rc::new(storage.open_stored(&name)?);
    let file = SliceSource::new(stored, offset, to.size).map_err(unreadable)?;
    let mut digest = RunningDigest::default();
    copy_to_stored_file(
        storage,
        &SourceBody::new(Rc::new(file)),
        to,
        |piece| digest.update(piece),
        unreadable,
    )?;
    Ok(if digest.finish() == to.sha256 {
        CopyCheck::Listed
    } else {
        CopyCheck::Differs
    })
}
