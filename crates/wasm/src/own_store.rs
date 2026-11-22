// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use futures_util::lock::Mutex;
use release::{BuiltImageFiles, PartitionName};

use crate::page::Storage;
use crate::release_files_failure::ReleaseFilesError;
use crate::stored_files::{StoredName, create_shared_stored_file};

pub(crate) struct OwnStore<'a> {
    partition: &'a PartitionName,
    size: u64,
    created: Mutex<bool>,
}

impl<'a> OwnStore<'a> {
    pub(crate) fn of(files: &BuiltImageFiles<'a>) -> Self {
        Self {
            partition: files.partition,
            size: files.unshared.len(),
            created: Mutex::new(false),
        }
    }

    pub(crate) async fn create_once(&self, storage: &Storage) -> Result<(), ReleaseFilesError> {
        let mut created = self.created.lock().await;
        if !*created {
            let name = StoredName::OwnStore(self.partition).to_string();
            create_shared_stored_file(storage, &name, self.size).await?;
            *created = true;
        }
        Ok(())
    }
}
