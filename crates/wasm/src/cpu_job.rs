// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::built_images::ImageBuild;
use crate::cpu_page::{CpuPage, CpuStorage};
use crate::host::HostFailure;
use crate::page::Storage;
use crate::picked_files::PickedFilesCheck;
use crate::release_files_failure::{CpuFailure, ReleaseFilesError};
use crate::reset_decode::{FromBlockStart, FromReset};
use crate::stock_files::{PackageFilesRead, StockFilesRead, StockImageUnpack};

macro_rules! cpu_jobs {
    ($($kind:ident($work:ty)),* $(,)?) => {
        #[derive(Deserialize, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub(crate) enum CpuJob {
            $($kind($work)),*
        }

        $(impl From<$work> for CpuJob {
            fn from(work: $work) -> Self {
                Self::$kind(work)
            }
        })*

        impl CpuJob {
            async fn run(self, page: &CpuStorage) -> Result<JsValue, JsValue> {
                match self {
                    $(Self::$kind(work) => reply_of(work.run(page).await)),*
                }
            }
        }
    };
}

cpu_jobs!(
    CheckPickedFiles(PickedFilesCheck),
    ReadStockFiles(FromBlockStart<StockFilesRead>),
    ReadStockFilesFromReset(FromReset<StockFilesRead>),
    UnpackStockImage(FromBlockStart<StockImageUnpack>),
    UnpackStockImageFromReset(FromReset<StockImageUnpack>),
    ReadPackageFiles(PackageFilesRead),
    BuildImage(ImageBuild),
);

pub(crate) trait CpuWork: Into<CpuJob> {
    type Reply: Serialize + DeserializeOwned;

    async fn run(self, page: &CpuStorage) -> Result<Self::Reply, ReleaseFilesError>;
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum JobFile {
    File {
        name: String,
        #[serde(with = "serde_wasm_bindgen::preserve")]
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
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum JobOutcome<R> {
    Done { reply: R },
    Refused { failure: CpuFailure },
}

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
pub async fn run_cpu_job(page: CpuPage, job: JsValue) -> Result<JsValue, JsValue> {
    let job: CpuJob = serde_wasm_bindgen::from_value(job)
        .map_err(|error| HostFailure::contract_violation(error.to_string()).to_error())?;
    job.run(&CpuStorage::new(page)).await
}

fn reply_of<R: Serialize>(ended: Result<R, ReleaseFilesError>) -> Result<JsValue, JsValue> {
    let outcome = match ended {
        Ok(reply) => JobOutcome::Done { reply },
        Err(failure) => JobOutcome::Refused {
            failure: CpuFailure::of(&failure),
        },
    };
    serde_wasm_bindgen::to_value(&outcome).map_err(|error| {
        JsValue::from(HostFailure::contract_violation(error.to_string()).to_error())
    })
}
