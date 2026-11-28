// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::host::HostFailure;
use crate::kept_stores::{RecordSink, StoreRecord, recorded_lines};
use crate::release_files_failure::ReleaseFilesError;

/// A record that a test reads from memory.
#[derive(Clone, Default)]
pub(crate) struct RecordInMemory {
    bytes: Rc<RefCell<Vec<u8>>>,
    removed: Rc<Cell<bool>>,
    removal_fails: bool,
}

impl RecordInMemory {
    pub(crate) fn failing_removal() -> Self {
        Self {
            removal_fails: true,
            ..Self::default()
        }
    }

    pub(crate) fn start<H: Serialize, L: Serialize>(
        &self,
        header: &H,
        kept: &[L],
    ) -> StoreRecord<L> {
        StoreRecord::start(
            "stock-0-part-0.7z.done".to_owned(),
            Box::new(self.clone()),
            header,
            kept,
        )
        .expect("a record in memory takes every line")
    }

    pub(crate) fn lines<H, L>(&self, header: &H) -> Vec<L>
    where
        H: DeserializeOwned + PartialEq,
        L: DeserializeOwned,
    {
        recorded_lines(&self.bytes.borrow(), header).expect("the record starts with its header")
    }

    pub(crate) fn is_removed(&self) -> bool {
        self.removed.get()
    }
}

impl RecordSink for RecordInMemory {
    fn append(&mut self, lines: &[u8]) -> Result<(), ReleaseFilesError> {
        self.bytes.borrow_mut().extend_from_slice(lines);
        Ok(())
    }

    fn remove(self: Box<Self>) -> LocalBoxFuture<'static, Result<(), HostFailure>> {
        let removed = if self.removal_fails {
            Err(HostFailure::storage_full(
                "No space available for this operation.",
            ))
        } else {
            self.removed.set(true);
            Ok(())
        };
        ready(removed).boxed_local()
    }
}
