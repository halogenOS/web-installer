// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::ops::Deref;
use std::time::Duration;

use byte_io::SourceError;
use fastboot::PhoneReturn;
use js_sys::{Promise, Uint8Array};
use release::ChunkOperationKind;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tsify::Tsify;
use wasm_bindgen::prelude::{Closure, wasm_bindgen};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::carrier::Carrier;
use crate::cpu_job::JobWorkers;
use crate::cpu_job_run::{AbortController, CpuJobRun};
use crate::file_digest::FileDigest;
use crate::host::{HostFailure, page_number};
use crate::host_link::PageLink;
use crate::host_sink::HostSink;
use crate::host_source::HostSource;
use crate::number::integer_of;
use crate::phone_problem::{OpenFailure, open_chosen_phone, returned_link_of};
use crate::progress::Progress;
use crate::range_arrival::RangeArrival;
use crate::retry::TransferFailure;
use crate::stored_files::StoredFileUnreadable;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "ReleaseSite")]
    #[derive(Clone)]
    pub type ReleaseSite;

    #[wasm_bindgen(method, catch, js_name = fetchReleases)]
    fn fetch_releases(this: &ReleaseSite) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = fetchReleaseManifest)]
    fn fetch_release_manifest(this: &ReleaseSite, release: u64) -> Result<Promise, JsValue>;

    #[wasm_bindgen(extends = ReleaseSite)]
    #[derive(Clone)]
    pub type StoragePage;

    #[wasm_bindgen(method, catch, js_name = keepFiles)]
    fn keep_files(this: &StoragePage, names: Vec<String>) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = createFile)]
    fn create_file(this: &StoragePage, name: &str, size: JsValue) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = createSessionFile)]
    fn create_session_file(
        this: &StoragePage,
        name: &str,
        size: JsValue,
    ) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch)]
    fn download(
        this: &StoragePage,
        address: &str,
        target: JsValue,
        digest: FileDigest,
    ) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = downloadRange)]
    fn download_range(
        this: &StoragePage,
        address: &str,
        target: JsValue,
        arrival: RangeArrival,
    ) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch)]
    fn file(this: &StoragePage, name: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = fileFrom)]
    fn file_from(this: &StoragePage, name: &str, offset: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = sealedFile)]
    fn sealed_file(this: &StoragePage, name: &str) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = readFile)]
    fn read_file(this: &StoragePage, file: &JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = runOnCpu)]
    fn run_on_cpu(
        this: &StoragePage,
        job: JsValue,
        workers: JsValue,
        signal: JsValue,
        report: &Closure<dyn Fn(JsValue)>,
    ) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, js_name = stockReaders)]
    fn stock_readers(this: &StoragePage) -> JsValue;

    #[wasm_bindgen(method, catch, js_name = readByteByRange)]
    fn read_byte_by_range(
        this: &StoragePage,
        address: &str,
        offset: JsValue,
    ) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = canDownload)]
    fn can_download(this: &StoragePage, address: &str) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = pickedFiles)]
    fn picked_files(this: &StoragePage) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = removeFile)]
    fn remove_file(this: &StoragePage, name: &str) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method)]
    fn report(this: &StoragePage, progress: JsValue);

    #[wasm_bindgen(extends = StoragePage, extends = ReleaseSite, typescript_type = "InstallPage")]
    #[derive(Clone)]
    pub type InstallPage;

    #[wasm_bindgen(method, catch, js_name = chosenPhone)]
    fn chosen_phone(this: &InstallPage) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = openPhone)]
    fn open_phone(this: &InstallPage, phone: &JsValue) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = reopenPhone)]
    fn reopen_phone(this: &InstallPage) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, js_name = showPhoneMessage)]
    fn show_phone_message(this: &InstallPage, text: &str);

    #[wasm_bindgen(
        extends = StoragePage,
        extends = ReleaseSite,
        typescript_type = "CompressionPage"
    )]
    #[derive(Clone)]
    pub type CompressionPage;

    #[wasm_bindgen(method, js_name = chunkCompressors)]
    fn chunk_compressors(this: &CompressionPage) -> JsValue;

    #[wasm_bindgen(method, catch, js_name = compressChunk)]
    fn compress_chunk(
        this: &CompressionPage,
        kind: JsValue,
        chunk: &Uint8Array,
    ) -> Result<Promise, JsValue>;

    #[wasm_bindgen(
        extends = CompressionPage,
        extends = StoragePage,
        extends = ReleaseSite,
        typescript_type = "PackagePage"
    )]
    #[derive(Clone)]
    pub type PackagePage;

    #[wasm_bindgen(method, catch, js_name = writePackage)]
    fn write_package(this: &PackagePage, bytes: &Uint8Array) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = closePackage)]
    fn close_package(this: &PackagePage) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, js_name = storedPackageName)]
    fn stored_package_name(this: &PackagePage) -> JsValue;

    #[wasm_bindgen(
        extends = CompressionPage,
        extends = StoragePage,
        extends = ReleaseSite,
        typescript_type = "SideloadPage"
    )]
    #[derive(Clone)]
    pub type SideloadPage;

    #[wasm_bindgen(method, catch, js_name = chosenPhone)]
    pub(crate) fn chosen_phone(this: &SideloadPage) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = openPhone)]
    pub(crate) fn open_phone(this: &SideloadPage, phone: &JsValue) -> Result<Promise, JsValue>;
}

#[derive(Deserialize, Tsify)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Transfer<T> {
    Received { value: T },
    Failed { failure: TransferFailure },
}

#[wasm_bindgen(typescript_custom_section)]
const TRANSFER_END_DECLARATION: &str = r#"export type TransferEnd = Transfer<unknown>["kind"];"#;

#[derive(Deserialize, Tsify)]
pub(crate) struct PickedPageFile {
    pub(crate) name: String,
    #[serde(with = "serde_wasm_bindgen::preserve")]
    #[tsify(type = "File")]
    pub(crate) file: JsValue,
}

/// The bytes of a stored file that a download fills.
#[derive(Serialize, Tsify)]
pub(crate) struct DownloadTarget<'a> {
    pub(crate) name: &'a str,
    pub(crate) offset: u64,
    pub(crate) size: u64,
}

/// The `length` bytes from `offset` of the remote file, stored from `stored_at` in the stored file
/// `name`.
#[derive(Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RangeDownloadTarget<'a> {
    pub(crate) name: &'a str,
    pub(crate) offset: u64,
    pub(crate) length: u64,
    pub(crate) stored_at: u64,
}

/// The `stored` bytes of a range download, and how the bytes of the attempt that completed it
/// arrived.
#[derive(Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredRange {
    pub(crate) stored: u64,
    pub(crate) last_attempt: AttemptArrival,
}

/// The `bytes` that an attempt of a download received in `milliseconds` from its first byte to
/// its end.
#[derive(Deserialize, Tsify)]
pub(crate) struct AttemptArrival {
    pub(crate) bytes: u64,
    pub(crate) milliseconds: f64,
}

impl AttemptArrival {
    /// The time of the attempt, zero where the page gave none that a [`Duration`] can hold.
    pub(crate) fn elapsed(&self) -> Duration {
        Duration::try_from_secs_f64(self.milliseconds / MILLISECONDS_PER_SECOND).unwrap_or_default()
    }
}

const MILLISECONDS_PER_SECOND: f64 = 1000.0;

#[derive(Deserialize, Tsify)]
pub(crate) struct KeptFile {
    pub(crate) name: String,
    pub(crate) size: u64,
}

#[derive(Clone)]
pub(crate) struct Page {
    page: InstallPage,
    storage: Storage,
}

impl Page {
    pub(crate) fn new(page: InstallPage) -> Self {
        Self {
            storage: Storage(page.clone().into()),
            page,
        }
    }

    pub(crate) async fn open_phone(&self) -> Result<PageLink, OpenFailure> {
        open_chosen_phone(&self.storage, self.page.chosen_phone(), |phone| {
            self.page.open_phone(phone)
        })
        .await
    }

    pub(crate) async fn reopen_phone(&self) -> Result<PhoneReturn<PageLink>, OpenFailure> {
        returned_link_of(self.page.reopen_phone()).await
    }

    pub(crate) fn show_phone_message(&self, text: &str) {
        self.page.show_phone_message(text);
    }
}

impl Deref for Page {
    type Target = Storage;

    fn deref(&self) -> &Storage {
        &self.storage
    }
}

#[derive(Clone)]
pub(crate) struct Storage(StoragePage);

impl Storage {
    pub(crate) fn new(page: StoragePage) -> Self {
        Self(page)
    }

    pub(crate) fn site(&self) -> &ReleaseSite {
        &self.0
    }

    pub(crate) async fn keep_files(
        &self,
        names: Vec<String>,
    ) -> Result<Vec<KeptFile>, HostFailure> {
        settle(self.0.keep_files(names)).await
    }

    pub(crate) async fn create_file(&self, name: &str, size: u64) -> Result<(), HostFailure> {
        let _created: JsValue = settle_value(self.0.create_file(name, page_number(size)?)).await?;
        Ok(())
    }

    /// Creates a stored file that page storage removes when the install session ends.
    pub(crate) async fn create_session_file(
        &self,
        name: &str,
        size: u64,
    ) -> Result<(), HostFailure> {
        let _created: JsValue =
            settle_value(self.0.create_session_file(name, page_number(size)?)).await?;
        Ok(())
    }

    /// Starts a download of `address` into `target`. The page writes each byte that the host sends
    /// at the place of the target that `digest` has received up to, hands it to `digest`, and asks
    /// the host only for the bytes past that place. A digest that already covers the first bytes
    /// of the target makes the download continue them.
    pub(crate) fn start_download(
        &self,
        address: &str,
        target: &DownloadTarget<'_>,
        digest: &FileDigest,
    ) -> Result<Download, HostFailure> {
        let promise = self
            .0
            .download(address, to_page_value(target)?, digest.share())?;
        Ok(Download(JsFuture::from(promise)))
    }

    /// Starts a download of `target` from `address`, handing each piece to `arrival`.
    pub(crate) fn start_range_download(
        &self,
        address: &str,
        target: &RangeDownloadTarget<'_>,
        arrival: &RangeArrival,
    ) -> Result<Download, HostFailure> {
        let promise = self
            .0
            .download_range(address, to_page_value(target)?, arrival.share())?;
        Ok(Download(JsFuture::from(promise)))
    }

    fn file(&self, name: &str) -> Result<JsValue, HostFailure> {
        Ok(self.0.file(name)?)
    }

    pub(crate) fn open_stored(&self, name: &str) -> Result<HostSource, StoredFileUnreadable> {
        self.file(name)
            .map_err(SourceError::from)
            .and_then(HostSource::open)
            .map_err(|source| StoredFileUnreadable {
                name: name.to_owned(),
                source,
            })
    }

    pub(crate) fn file_from(&self, name: &str, offset: u64) -> Result<JsValue, HostFailure> {
        Ok(self.0.file_from(name, page_number(offset)?)?)
    }

    /// Writes the bytes that the page took for the stored file `name` to storage.
    pub(crate) fn flush_file(&self, name: &str) -> io::Result<()> {
        HostSink::open(self.file_from(name, 0)?)?.flush()
    }

    pub(crate) async fn sealed_file(&self, name: &str) -> Result<JsValue, HostFailure> {
        settle_value(self.0.sealed_file(name)).await
    }

    pub(crate) fn read_file(&self, file: &JsValue) -> Result<HostSource, SourceError> {
        HostSource::opened(self.0.read_file(file))
    }

    /// Starts `job` on the processor workers `workers`, and hands `report` each progress that the
    /// job reports while it runs. A progress that `report` fails on ends the job at once with that
    /// failure.
    pub(crate) fn start_cpu_job(
        &self,
        job: JsValue,
        workers: JobWorkers,
        report: impl Fn(JsValue) -> Result<(), HostFailure> + 'static,
    ) -> Result<CpuJobRun, HostFailure> {
        let workers =
            serde_wasm_bindgen::to_value(&workers).expect("serde writes a unit variant as text");
        let abort = AbortController::new();
        let end_at_once = abort.clone();
        let report: Closure<dyn Fn(JsValue)> = Closure::new(move |progress| {
            if let Err(failure) = report(progress) {
                end_at_once.abort_with(&failure.to_error());
            }
        });
        let outcome = self.0.run_on_cpu(job, workers, abort.signal(), &report)?;
        Ok(CpuJobRun::new(outcome, abort, report))
    }

    /// The reader jobs on a stock archive that the processor workers run at once now: the readers,
    /// and one more where another reader may join.
    pub(crate) fn stock_readers(&self) -> Result<NonZeroUsize, HostFailure> {
        count_of(&self.0.stock_readers(), "stockReaders")
    }

    /// The byte at `offset` of the file at `address`, `None` where the address does not answer a
    /// range of it with that byte.
    pub(crate) async fn read_byte_by_range(
        &self,
        address: &str,
        offset: u64,
    ) -> Result<Option<u8>, HostFailure> {
        settle(self.0.read_byte_by_range(address, page_number(offset)?)).await
    }

    pub(crate) async fn can_download(&self, address: &str) -> Result<bool, HostFailure> {
        settle(self.0.can_download(address)).await
    }

    pub(crate) async fn picked_files(&self) -> Result<Vec<PickedPageFile>, HostFailure> {
        settle(self.0.picked_files()).await
    }

    pub(crate) async fn remove_file(&self, name: &str) -> Result<(), HostFailure> {
        let _removed: JsValue = settle_value(self.0.remove_file(name)).await?;
        Ok(())
    }

    pub(crate) fn report(&self, progress: &Progress<'_>) {
        self.0.report(progress.to_page_value());
    }

    /// Hands the page `progress`, a progress that a processor job reported.
    pub(crate) fn report_job_progress(&self, progress: JobProgress) {
        self.0.report(progress.0);
    }
}

/// A progress that a processor job reports for the page, handed on as the job reported it.
#[derive(Deserialize)]
#[serde(transparent)]
pub(crate) struct JobProgress(#[serde(with = "serde_wasm_bindgen::preserve")] JsValue);

pub(crate) struct PackageFile {
    page: PackagePage,
    carrier: Carrier,
    stored_name: Option<String>,
}

impl PackageFile {
    pub(crate) fn new(page: PackagePage) -> Result<Self, HostFailure> {
        let stored_name = read_value(page.stored_package_name())?;
        Ok(Self {
            page,
            carrier: Carrier::new(),
            stored_name,
        })
    }

    /// The name of the package file when page storage holds it.
    pub(crate) fn stored_name(&self) -> Option<&str> {
        self.stored_name.as_deref()
    }

    pub(crate) async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let view = self.carrier.carry(bytes)?;
        let _written: JsValue = settle_value(self.page.write_package(&view))
            .await
            .map_err(io::Error::from)?;
        Ok(())
    }

    pub(crate) async fn close(self) -> Result<(), HostFailure> {
        let _closed: JsValue = settle_value(self.page.close_package()).await?;
        Ok(())
    }
}

pub(crate) struct ChunkCompressors(CompressionPage);

impl ChunkCompressors {
    pub(crate) fn new(page: CompressionPage) -> Self {
        Self(page)
    }

    pub(crate) fn count(&self) -> Result<NonZeroUsize, HostFailure> {
        count_of(&self.0.chunk_compressors(), "chunkCompressors")
    }

    pub(crate) fn start(
        &self,
        kind: ChunkOperationKind,
        chunk: &[u8],
    ) -> Result<Compression, HostFailure> {
        let kind =
            serde_wasm_bindgen::to_value(&kind).expect("serde writes a unit variant as text");
        let promise = self.0.compress_chunk(kind, &Uint8Array::from(chunk))?;
        Ok(Compression(JsFuture::from(promise)))
    }
}

pub(crate) struct Compression(JsFuture);

impl Compression {
    pub(crate) async fn data(self) -> Result<Vec<u8>, HostFailure> {
        self.0
            .await?
            .dyn_into::<Uint8Array>()
            .map(|data| data.to_vec())
            .map_err(|_| HostFailure::contract_violation("compressChunk must give a Uint8Array"))
    }
}

pub(crate) async fn fetch_releases(site: &ReleaseSite) -> Result<Transfer<String>, HostFailure> {
    settle(site.fetch_releases()).await
}

pub(crate) async fn fetch_release_manifest(
    site: &ReleaseSite,
    release: u64,
) -> Result<Transfer<String>, HostFailure> {
    settle(site.fetch_release_manifest(release)).await
}

pub(crate) struct Download(JsFuture);

impl Download {
    pub(crate) async fn end<T: DeserializeOwned>(self) -> Result<Transfer<T>, HostFailure> {
        read_value(self.0.await?)
    }
}

pub(crate) async fn settle_value(called: Result<Promise, JsValue>) -> Result<JsValue, HostFailure> {
    Ok(JsFuture::from(called?).await?)
}

pub(crate) async fn settle<T: DeserializeOwned>(
    called: Result<Promise, JsValue>,
) -> Result<T, HostFailure> {
    read_value(settle_value(called).await?)
}

/// The count that the page method `method` gave as `value`.
fn count_of(value: &JsValue, method: &str) -> Result<NonZeroUsize, HostFailure> {
    let not_a_count =
        || HostFailure::contract_violation(format!("{method} must give a whole number above 0"));
    let number = value.as_f64().ok_or_else(not_a_count)?;
    usize::try_from(integer_of(number)?)
        .ok()
        .and_then(NonZeroUsize::new)
        .ok_or_else(not_a_count)
}

fn read_value<T: DeserializeOwned>(value: JsValue) -> Result<T, HostFailure> {
    serde_wasm_bindgen::from_value(value)
        .map_err(|error| HostFailure::contract_violation(error.to_string()))
}

fn to_page_value<T: Serialize>(value: &T) -> Result<JsValue, HostFailure> {
    Ok(serde_wasm_bindgen::to_value(value).map_err(JsValue::from)?)
}
