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
use crate::progress::Progress;
use crate::release_files_failure::ReleaseFilesError;
use crate::reset_decode::{ArchiveDecode, DecodeStart};

/// The walk over the chunk headers of the block of the stock image of `partition` that reads the
/// decoder starts of the image, for the jobs that copy the stock files of the built image `built`.
#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct RunStartsWalk {
    pub(crate) parts: Vec<JobFile>,
    pub(crate) partition: PartitionName,
    pub(crate) built: PartitionName,
}

/// The bytes of the stock firmware that the walk before the copy of the stock files of the built
/// image of `partition` has read. The walk ends at the chunk with the last byte of the stock image,
/// whose place in the archive the walk finds only when it gets there.
#[derive(Debug, Deserialize, Serialize, Tsify)]
pub(crate) struct StockFilesSought {
    pub(crate) partition: PartitionName,
    pub(crate) walked: u64,
}

impl ArchiveDecode for RunStartsWalk {
    type Decoded = Option<WalkedStarts>;
    type Report = JobProgress;

    async fn decode(
        self,
        page: &CpuStorage,
        from: DecodeStart,
    ) -> Result<Option<WalkedStarts>, ReleaseFilesError> {
        let (reporter, built) = (page.clone(), self.built);
        JobArchive::open(page, &self.parts)?.walk_starts(&self.partition, from, move |walked| {
            reporter.report(&Progress::SeekingStockFiles(StockFilesSought {
                partition: built.clone(),
                walked,
            }));
        })
    }
}
