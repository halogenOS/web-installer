// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::{self, BufWriter, IntoInnerError, Write};
use std::num::NonZeroUsize;
use std::rc::Rc;

use byte_io::{ByteSource, SourceError};
use release::PartitionName;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::cpu_job::JobFile;
use crate::host::{HostFailure, page_number};
use crate::host_sink::HostSink;
use crate::host_source::HostSource;
use crate::progress::Progress;
use crate::stock_file_sink::StockFileSink;
use crate::stored_files::StoredName;

/// Each request that writes a stored file carries up to this many bytes, so that a 3 GiB image
/// takes 768 requests to the worker that holds the stored files instead of one for each piece of
/// the image, and a stock file takes one request instead of one for each piece of its body.
const STORED_WRITE_BATCH: usize = 4 << 20;

/// Each decoder of a stock archive asks the page for this many packed bytes at a time, so that
/// a decoder takes one request to the worker that holds the stored files, or one read of a picked
/// file, for each 4 MiB of the archive.
pub(crate) const STORED_READ_BATCH: NonZeroUsize = NonZeroUsize::new(4 << 20).unwrap();

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "CpuPage")]
    #[derive(Clone)]
    pub type CpuPage;

    #[wasm_bindgen(method, catch, js_name = readFile)]
    fn read_file(this: &CpuPage, file: &JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch)]
    fn file(this: &CpuPage, name: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = fileFrom)]
    fn file_from(this: &CpuPage, name: &str, offset: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method)]
    fn report(this: &CpuPage, progress: JsValue);
}

#[derive(Clone)]
pub(crate) struct CpuStorage(CpuPage);

impl CpuStorage {
    pub(crate) fn new(page: CpuPage) -> Self {
        Self(page)
    }

    pub(crate) fn read_job_files<E>(
        &self,
        files: &[JobFile],
        unreadable: impl Fn(&JobFile, SourceError) -> E,
    ) -> Result<Vec<Rc<dyn ByteSource>>, E> {
        files
            .iter()
            .map(|file| {
                let source: Rc<dyn ByteSource> = Rc::new(
                    self.read_job_file(file)
                        .map_err(|error| unreadable(file, error))?,
                );
                Ok(source)
            })
            .collect()
    }

    pub(crate) fn read_job_file(&self, file: &JobFile) -> Result<HostSource, SourceError> {
        HostSource::opened(match file {
            JobFile::File { file, .. } => self.0.read_file(file),
            JobFile::Filling { name } => self.0.file(name),
        })
    }

    pub(crate) fn file_writer_from(
        &self,
        name: &str,
        offset: u64,
    ) -> Result<BatchedFileWriter, HostFailure> {
        let file = HostSink::open(self.0.file_from(name, page_number(offset)?)?)?;
        Ok(BatchedFileWriter(BufWriter::with_capacity(
            STORED_WRITE_BATCH,
            file,
        )))
    }

    pub(crate) fn image_writer(
        &self,
        partition: &PartitionName,
    ) -> Result<BatchedFileWriter, HostFailure> {
        self.file_writer_from(&StoredName::Image(partition).to_string(), 0)
    }

    pub(crate) fn report(&self, progress: &Progress<'_>) {
        self.0.report(progress.to_page_value());
    }
}

pub(crate) struct BatchedFileWriter(BufWriter<HostSink>);

impl Write for BatchedFileWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl StockFileSink for BatchedFileWriter {
    fn write_out_held_bytes(self) -> io::Result<()> {
        let _stored_file_flushed_when_the_page_closes_it: HostSink =
            self.0.into_inner().map_err(IntoInnerError::into_error)?;
        Ok(())
    }
}
