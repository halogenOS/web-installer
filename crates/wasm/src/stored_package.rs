// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::Write;

use crate::host_sink::HostSink;
use crate::host_source::HostSource;
use crate::package::PackageTarget;
use crate::package_failure::PackageFailure;
use crate::page::Storage;
use crate::release_files_failure::ReleaseFilesError;
use crate::stored_files::StoredName;

/// The OTA package of a run, written into the stored file [`StoredName::Package`], which page
/// storage removes when the install session ends.
pub(crate) struct StoredPackage {
    name: String,
    sink: HostSink,
}

impl StoredPackage {
    fn name() -> String {
        StoredName::Package.to_string()
    }

    pub(crate) async fn create(storage: &Storage, size: u64) -> Result<Self, PackageFailure> {
        let name = Self::name();
        storage
            .create_session_file(&name, size)
            .await
            .map_err(|failure| ReleaseFilesError::store_write(&name, failure))?;
        let sink = storage
            .file_from(&name, 0)
            .and_then(HostSink::open)
            .map_err(|failure| ReleaseFilesError::store_write(&name, failure))?;
        Ok(Self { name, sink })
    }

    /// Opens the written package for reading.
    pub(crate) fn open(storage: &Storage) -> Result<HostSource, PackageFailure> {
        Ok(storage
            .open_stored(&Self::name())
            .map_err(ReleaseFilesError::from)?)
    }

    fn write_failure(&self, source: std::io::Error) -> PackageFailure {
        ReleaseFilesError::store_write(&self.name, source).into()
    }
}

impl PackageTarget for StoredPackage {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), PackageFailure> {
        self.sink
            .write_all(bytes)
            .map_err(|source| self.write_failure(source))
    }

    async fn close(mut self) -> Result<(), PackageFailure> {
        self.sink
            .flush()
            .map_err(|source| self.write_failure(source))
    }
}
