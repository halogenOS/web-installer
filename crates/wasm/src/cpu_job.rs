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
use crate::reset_decode::FromReset;
use crate::stock_files::{StockFilesRead, StockImageUnpack};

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
    ReadStockFiles(StockFilesRead),
    ReadStockFilesFromReset(FromReset<StockFilesRead>),
    UnpackStockImage(StockImageUnpack),
    UnpackStockImageFromReset(FromReset<StockImageUnpack>),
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
struct JobReply<R> {
    reply: R,
}

pub(crate) async fn run_on_cpu<W: CpuWork>(
    storage: &Storage,
    work: W,
) -> Result<W::Reply, ReleaseFilesError> {
    let job = serde_wasm_bindgen::to_value(&work.into())
        .map_err(|error| HostFailure::contract_violation(error.to_string()))?;
    let ended = storage.start_cpu_job(job)?.await.map_err(|thrown| {
        serde_wasm_bindgen::from_value(thrown.clone()).map_or_else(
            |_| ReleaseFilesError::Page(HostFailure::of_exception(&thrown)),
            ReleaseFilesError::OnCpu,
        )
    })?;
    let JobReply { reply } = serde_wasm_bindgen::from_value(ended)
        .map_err(|error| HostFailure::contract_violation(error.to_string()))?;
    Ok(reply)
}

/// # Errors
///
/// Fails with the failure of the job, which the engine worker reads, and with a
/// [host contract violation](crate#failures) when `job` is not a job.
#[wasm_bindgen(js_name = runCpuJob)]
pub async fn run_cpu_job(page: CpuPage, job: JsValue) -> Result<JsValue, JsValue> {
    let job: CpuJob = serde_wasm_bindgen::from_value(job)
        .map_err(|error| HostFailure::contract_violation(error.to_string()).to_error())?;
    job.run(&CpuStorage::new(page)).await
}

fn reply_of<R: Serialize>(ended: Result<R, ReleaseFilesError>) -> Result<JsValue, JsValue> {
    let page_value = |value: Result<JsValue, serde_wasm_bindgen::Error>| {
        value.map_err(|error| {
            JsValue::from(HostFailure::contract_violation(error.to_string()).to_error())
        })
    };
    match ended {
        Ok(reply) => page_value(serde_wasm_bindgen::to_value(&JobReply { reply })),
        Err(failure) => Err(page_value(serde_wasm_bindgen::to_value(&CpuFailure::of(
            &failure,
        )))?),
    }
}
