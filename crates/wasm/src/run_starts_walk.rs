// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use image_archive::WalkedStarts;
use release::PartitionName;
use serde::{Deserialize, Serialize};
use tsify::Tsify;

use crate::cpu_job::JobFile;
use crate::cpu_page::CpuStorage;
use crate::image_archive_files::JobArchive;
use crate::page::JobProgress;
use crate::release_files_failure::ReleaseFilesError;
use crate::reset_decode::{ArchiveDecode, DecodeStart};

/// The walk over the chunk headers of the block of the stock image of `partition` that reads the
/// decoder starts of the image, for the jobs that copy its files.
#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct RunStartsWalk {
    pub(crate) parts: Vec<JobFile>,
    pub(crate) partition: PartitionName,
}

impl ArchiveDecode for RunStartsWalk {
    type Decoded = Option<WalkedStarts>;
    type Report = JobProgress;

    async fn decode(
        self,
        page: &CpuStorage,
        from: DecodeStart,
    ) -> Result<Option<WalkedStarts>, ReleaseFilesError> {
        JobArchive::open(page, &self.parts)?.walk_starts(&self.partition, from)
    }
}
