// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::Write;

use byte_io::{ByteSource, SourceError};

use crate::host_sink::HostSink;
use crate::host_source::HostSource;
use crate::page::Storage;

pub(crate) struct MirroredPart {
    remote: HostSource,
    storage: Storage,
    stored: String,
}

impl MirroredPart {
    pub(crate) fn new(remote: HostSource, storage: Storage, stored: String) -> Self {
        Self {
            remote,
            storage,
            stored,
        }
    }

    fn copy_to_store(&self, offset: u64, bytes: &[u8]) -> Result<(), SourceError> {
        let mut copy = HostSink::open(self.storage.file_from(&self.stored, offset)?)?;
        copy.write_all(bytes)
            .and_then(|()| copy.flush())
            .map_err(SourceError::Store)
    }
}

impl ByteSource for MirroredPart {
    fn len(&self) -> u64 {
        self.remote.len()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        self.remote.read_at(offset, buf)?;
        self.copy_to_store(offset, buf)
    }

    fn read_up_to(&self, offset: u64, len: u64) -> Result<Vec<u8>, SourceError> {
        let bytes = self.remote.read_up_to(offset, len)?;
        self.copy_to_store(offset, &bytes)?;
        Ok(bytes)
    }
}
