// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use byte_io::{ByteSource, SourceError};
use js_sys::Promise;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen_futures::JsFuture;

use crate::cpu_job::JobFile;
use crate::host::{HostFailure, page_number};
use crate::host_sink::HostSink;
use crate::host_source::HostSource;
use crate::progress::Progress;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "CpuPage")]
    pub type CpuPage;

    #[wasm_bindgen(method, catch, js_name = readFile)]
    fn read_file(this: &CpuPage, file: &JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = sharedFile)]
    fn shared_file(this: &CpuPage, name: &str) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = fileFrom)]
    fn file_from(this: &CpuPage, name: &str, offset: JsValue) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method)]
    fn report(this: &CpuPage, progress: JsValue);
}

pub(crate) struct CpuStorage(CpuPage);

impl CpuStorage {
    pub(crate) fn new(page: CpuPage) -> Self {
        Self(page)
    }

    pub(crate) async fn read_job_files<E>(
        &self,
        files: &[JobFile],
        unreadable: impl Fn(&JobFile, SourceError) -> E,
    ) -> Result<Vec<Rc<dyn ByteSource>>, E> {
        let mut sources = Vec::with_capacity(files.len());
        for file in files {
            let source: Rc<dyn ByteSource> = Rc::new(
                self.read_job_file(file)
                    .await
                    .map_err(|error| unreadable(file, error))?,
            );
            sources.push(source);
        }
        Ok(sources)
    }

    pub(crate) async fn read_job_file(&self, file: &JobFile) -> Result<HostSource, SourceError> {
        match file {
            JobFile::File { file, .. } => HostSource::opened(self.0.read_file(file)),
            JobFile::Filling { name } => {
                HostSource::opened(async { JsFuture::from(self.0.shared_file(name)?).await }.await)
            }
        }
    }

    pub(crate) async fn file_from(&self, name: &str, offset: u64) -> Result<HostSink, HostFailure> {
        let opening = self.0.file_from(name, page_number(offset)?)?;
        HostSink::open(JsFuture::from(opening).await?)
    }

    pub(crate) fn report(&self, progress: &Progress<'_>) {
        self.0.report(progress.to_page_value());
    }
}
