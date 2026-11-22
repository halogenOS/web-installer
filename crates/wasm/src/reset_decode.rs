// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use image_archive::ArchiveError;
use serde::{Deserialize, Serialize};

use crate::cpu_job::{CpuJob, CpuWork};
use crate::cpu_page::CpuStorage;
use crate::release_files_failure::{ReleaseFilesError, is_unreadable};

#[derive(Deserialize, Serialize)]
pub(crate) struct FromReset<W>(pub(crate) W);

#[derive(Deserialize, Serialize)]
pub(crate) enum ResetDecode<T> {
    Decoded(T),
    NoResetHere,
}

impl<W> CpuWork for FromReset<W>
where
    W: CpuWork,
    Self: Into<CpuJob>,
{
    type Reply = ResetDecode<W::Reply>;

    async fn run(self, page: &CpuStorage) -> Result<Self::Reply, ReleaseFilesError> {
        match self.0.run(page).await {
            Err(error) if decodes_from_no_reset(&error) => Ok(ResetDecode::NoResetHere),
            decoded => decoded.map(ResetDecode::Decoded),
        }
    }
}

fn decodes_from_no_reset(error: &ReleaseFilesError) -> bool {
    match error {
        ReleaseFilesError::ImageArchive(error) => {
            matches!(
                **error,
                ArchiveError::ImageDiffers { .. } | ArchiveError::Data(_)
            )
        }
        ReleaseFilesError::StockImageFile(error) => !is_unreadable(&**error),
        _ => false,
    }
}
