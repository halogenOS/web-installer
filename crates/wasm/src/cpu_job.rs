// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use byte_io::SourceError;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use tsify::{Ts, Tsify};
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::built_images::ImageBuild;
use crate::cpu_page::{CpuPage, CpuStorage};
use crate::host::HostFailure;
use crate::image_archive_files::WrittenBytes;
use crate::page::Storage;
use crate::picked_files::{PickedContent, PickedFileRead};
use crate::release_files_failure::{CpuFailure, ReleaseFilesError};
use crate::reset_decode::{FromBlockStart, FromReset, ResetDecode};
use crate::stock_files::{PackageFilesCopy, PackageFilesRead, StockFilesRead, StockImageUnpack};
use crate::stored_files::StoredFileUnreadable;

macro_rules! cpu_jobs {
    ($($kind:ident($work:ty) -> $reply:ty),* $(,)?) => {
        #[derive(Deserialize, Serialize, Tsify)]
        #[serde(rename_all = "snake_case")]
        pub(crate) enum CpuJob {
            $($kind($work)),*
        }

        #[derive(Serialize, Tsify)]
        #[serde(untagged)]
        pub(crate) enum CpuJobReply {
            $($kind($reply)),*
        }

        $(impl From<$work> for CpuJob {
            fn from(work: $work) -> Self {
                Self::$kind(work)
            }
        })*

        impl CpuJob {
            async fn run(self, page: &CpuStorage) -> CpuJobOutcome {
                match self {
                    $(Self::$kind(work) => outcome_of(work.run(page).await.map(CpuJobReply::$kind))),*
                }
            }
        }
    };
}

cpu_jobs!(
    CheckPickedFile(PickedFileRead) -> PickedContent,
    ReadStockFiles(FromBlockStart<StockFilesRead>) -> (),
    ReadStockFilesFromReset(FromReset<StockFilesRead>) -> ResetDecode<()>,
    UnpackStockImage(FromBlockStart<StockImageUnpack>) -> WrittenBytes,
    UnpackStockImageFromReset(FromReset<StockImageUnpack>) -> ResetDecode<WrittenBytes>,
    ReadPackageFiles(PackageFilesRead) -> PackageFilesCopy,
    BuildImage(ImageBuild) -> Sha256Digest,
);

#[wasm_bindgen(typescript_custom_section)]
const CPU_JOB_KIND_DECLARATION: &str = r#"export type CpuJobKind = KeyOfEachMember<CpuJob>;"#;

pub(crate) trait CpuWork: Into<CpuJob> {
    type Reply: Serialize + DeserializeOwned;

    async fn run(self, page: &CpuStorage) -> Result<Self::Reply, ReleaseFilesError>;
}

#[derive(Clone, Deserialize, Serialize, Tsify)]
#[serde(rename_all = "snake_case")]
pub(crate) enum JobFile {
    File {
        name: String,
        #[serde(with = "serde_wasm_bindgen::preserve")]
        #[tsify(type = "File")]
        file: JsValue,
    },
    Filling {
        name: String,
    },
}

impl JobFile {
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::File { name, .. } | Self::Filling { name } => name,
        }
    }

    pub(crate) fn wrap_read_error(&self, source: SourceError) -> ReleaseFilesError {
        match self {
            Self::File { name, .. } => ReleaseFilesError::PickedRead {
                name: name.clone(),
                source,
            },
            Self::Filling { name } => StoredFileUnreadable {
                name: name.clone(),
                source,
            }
            .into(),
        }
    }
}

#[derive(Deserialize, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum JobOutcome<R> {
    Done { reply: R },
    Refused { failure: CpuFailure },
}

#[derive(Serialize, Tsify)]
#[serde(transparent)]
pub struct CpuJobOutcome(JobOutcome<CpuJobReply>);

#[wasm_bindgen(typescript_custom_section)]
const JOB_OUTCOME_KIND_DECLARATION: &str = r#"export type JobOutcomeKind = CpuJobOutcome["kind"];"#;

pub(crate) async fn run_on_cpu<W: CpuWork>(
    storage: &Storage,
    work: W,
) -> Result<W::Reply, ReleaseFilesError> {
    let job = serde_wasm_bindgen::to_value(&work.into())
        .map_err(|error| HostFailure::contract_violation(error.to_string()))?;
    let ended = storage
        .start_cpu_job(job)?
        .await
        .map_err(|thrown| ReleaseFilesError::Page(HostFailure::of_exception(&thrown)))?;
    match serde_wasm_bindgen::from_value(ended)
        .map_err(|error| HostFailure::contract_violation(error.to_string()))?
    {
        JobOutcome::Done { reply } => Ok(reply),
        JobOutcome::Refused { failure } => Err(ReleaseFilesError::OnCpu(failure)),
    }
}

/// Resolves to the outcome of the job: done with its reply, or refused with its failure.
///
/// # Errors
///
/// Fails with a [host contract violation](crate#failures) when `job` is not a job.
#[wasm_bindgen(js_name = runCpuJob)]
pub async fn run_cpu_job(
    page: CpuPage,
    #[wasm_bindgen(unchecked_param_type = "CpuJob")] job: JsValue,
) -> Result<Ts<CpuJobOutcome>, JsValue> {
    let job: CpuJob = serde_wasm_bindgen::from_value(job)
        .map_err(|error| HostFailure::contract_violation(error.to_string()).to_error())?;
    job.run(&CpuStorage::new(page))
        .await
        .into_ts()
        .map_err(|error| {
            HostFailure::contract_violation(error.to_string())
                .to_error()
                .into()
        })
}

fn outcome_of(ended: Result<CpuJobReply, ReleaseFilesError>) -> CpuJobOutcome {
    CpuJobOutcome(match ended {
        Ok(reply) => JobOutcome::Done { reply },
        Err(failure) => JobOutcome::Refused {
            failure: CpuFailure::of(&failure),
        },
    })
}
