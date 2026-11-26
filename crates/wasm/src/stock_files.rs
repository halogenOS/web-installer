// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::rc::Rc;
use std::{iter, slice};

use byte_io::{ByteSource, SourceError};
use futures_util::lock::Mutex;
use release::{ImagePath, PartitionName, Source, SourceIndex, StockPackage};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use stock_package::{CopyFileError, PackageError, PackageFiles};
use tsify::Tsify;
use wasm_bindgen::JsValue;

use crate::archive_ranges::{read_archive_files, unpack_from_ranges};
use crate::cpu_job::{CpuWork, JobFile, run_on_cpu};
use crate::cpu_page::CpuStorage;
use crate::host_sink::HostSink;
use crate::host_source::HostSource;
use crate::image_archive_files::{JobArchive, StockArchive, WrittenBytes, open_image_archive};
use crate::page::Storage;
use crate::progress::Progress;
use crate::release_files_failure::{PackageReading, ReleaseFilesError};
use crate::reset_decode::{ArchiveDecode, DecodeStart};
use crate::retry::{TransferFailure, pause_before_retry_millis};
use crate::stock_firmware_picks::PickedParts;
use crate::stored_files::{StockFileStore, StoredName, create_stored_file};

pub(crate) enum OpenedFirmware {
    OtaPackage(Mutex<OpenedPackage>),
    PickedOtaPackage(JobFile),
    ImageArchive(StockArchive),
}

#[derive(Clone, Copy)]
pub(crate) enum FirmwareSource<'r> {
    OtaPackage(&'r StockPackage),
    ImageArchive(&'r [StockPackage]),
}

impl<'r> FirmwareSource<'r> {
    pub(crate) fn of(source: &'r Source) -> Self {
        match source {
            Source::OtaPackage(package) => Self::OtaPackage(package),
            Source::ImageArchive { parts } => Self::ImageArchive(parts),
            Source::Git(_) => {
                unreachable!(
                    "Release::new accepts stock files and images only from firmware sources"
                )
            }
        }
    }

    pub(crate) fn parts(self) -> &'r [StockPackage] {
        match self {
            Self::OtaPackage(package) => slice::from_ref(package),
            Self::ImageArchive(parts) => parts,
        }
    }
}

pub(crate) async fn open_stock_firmware(
    storage: &Storage,
    index: SourceIndex,
    source: FirmwareSource<'_>,
    picked: &PickedParts,
) -> Result<OpenedFirmware, ReleaseFilesError> {
    Ok(match source {
        FirmwareSource::OtaPackage(package) => match picked.part(0) {
            Some(picked) => OpenedFirmware::PickedOtaPackage(picked.job_file()),
            None => OpenedFirmware::OtaPackage(Mutex::new(open_stock_package(storage, package)?)),
        },
        FirmwareSource::ImageArchive(parts) => {
            OpenedFirmware::ImageArchive(open_image_archive(storage, index, parts, picked).await?)
        }
    })
}

impl OpenedFirmware {
    pub(crate) async fn read_files(
        &self,
        storage: &Storage,
        built: &PartitionName,
        stock_files: &[StockFile],
    ) -> Result<(), ReleaseFilesError> {
        match self {
            Self::OtaPackage(package) => {
                let progress = reading_stock_files(built, total_size(stock_files));
                read_package_files(storage, &mut *package.lock().await, stock_files, progress).await
            }
            Self::PickedOtaPackage(package) => {
                let read = PackageFilesRead {
                    built: built.clone(),
                    package: package.clone(),
                    files: stock_files.to_vec(),
                };
                run_on_cpu(storage, read).await
            }
            Self::ImageArchive(archive) => {
                read_archive_files(storage, archive, built, stock_files).await
            }
        }
    }

    pub(crate) async fn unpack_image(
        &self,
        storage: &Storage,
        partition: &PartitionName,
        stock_partition: &PartitionName,
    ) -> Result<WrittenBytes, ReleaseFilesError> {
        let Self::ImageArchive(archive) = self else {
            unreachable!("Release::new accepts whole images only from image archives")
        };
        let name = StoredName::Image(partition).to_string();
        let len = archive.archive.image_len(stock_partition.as_str())?;
        create_stored_file(storage, &name, len).await?;
        unpack_from_ranges(storage, archive, stock_partition, partition).await
    }
}

pub(crate) fn total_size(stock_files: &[StockFile]) -> u64 {
    stock_files.iter().map(|file| file.size).sum()
}

fn reading_stock_files<'a>(
    built: &'a PartitionName,
    total: u64,
) -> impl Fn(u64) -> Progress<'a> + use<'a> {
    move |done| Progress::ReadingStockFiles {
        partition: built.as_str(),
        done,
        total,
    }
}

pub(crate) struct OpenedPackage {
    files: PackageFiles,
    reading: PackageReading,
}

fn open_stock_package(
    storage: &Storage,
    package: &StockPackage,
) -> Result<OpenedPackage, ReleaseFilesError> {
    let reading = PackageReading::Address;
    let file = storage.remote_file(package.address.as_str(), package.size)?;
    let file: Rc<dyn ByteSource> = Rc::new(open_package_file(file, reading)?);
    let files = PackageFiles::open(file).map_err(|source| reading.failure(source))?;
    Ok(OpenedPackage { files, reading })
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct PackageFilesRead {
    built: PartitionName,
    package: JobFile,
    files: Vec<StockFile>,
}

impl CpuWork for PackageFilesRead {
    type Reply = ();

    async fn run(self, page: &CpuStorage) -> Result<(), ReleaseFilesError> {
        let reading = PackageReading::PickedFile;
        let sources = page
            .read_job_files(slice::from_ref(&self.package), |file, source| {
                ReleaseFilesError::PickedRead {
                    name: file.name().to_owned(),
                    source,
                }
            })
            .await?;
        let mut package =
            PackageFiles::open(Rc::clone(&sources[0])).map_err(|source| reading.failure(source))?;
        let progress = reading_stock_files(&self.built, total_size(&self.files));
        let mut done = 0;
        page.report(&progress(done));
        for file in &self.files {
            let to = file.to.stored_name().to_string();
            let mut sink = page
                .file_from(&to, file.offset)
                .await
                .map_err(|failure| ReleaseFilesError::store_write(&to, failure))?;
            done += package
                .copy_file(
                    file.partition.as_str(),
                    file.path.as_str(),
                    file.sha256,
                    &mut sink,
                )
                .map_err(|error| match error {
                    CopyFileError::Sink(source) => ReleaseFilesError::store_write(&to, source),
                    CopyFileError::Package(error) => reading.failure(*error),
                })?;
            page.report(&progress(done));
        }
        Ok(())
    }
}

fn open_package_file(
    file: JsValue,
    reading: PackageReading,
) -> Result<HostSource, ReleaseFilesError> {
    HostSource::open(file).map_err(|source| reading.failure(PackageError::Read(source)))
}

#[derive(Clone, Deserialize, Serialize, Tsify)]
pub(crate) struct StockFile {
    pub(crate) partition: PartitionName,
    pub(crate) path: ImagePath,
    pub(crate) sha256: Sha256Digest,
    pub(crate) size: u64,
    pub(crate) to: StockFileStore,
    pub(crate) offset: u64,
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct StockFilesRead {
    pub(crate) built: PartitionName,
    pub(crate) parts: Vec<JobFile>,
    pub(crate) partition: PartitionName,
    pub(crate) files: Vec<StockFile>,
    pub(crate) copied_before: u64,
    pub(crate) total: u64,
}

impl ArchiveDecode for StockFilesRead {
    type Decoded = ();

    async fn decode(self, page: &CpuStorage, from: DecodeStart) -> Result<(), ReleaseFilesError> {
        let archive = JobArchive::open(page, &self.parts).await?;
        let progress = reading_stock_files(&self.built, self.total);
        page.report(&progress(self.copied_before));
        archive
            .read_files(page, &self.partition, &self.files, from, &|done| {
                page.report(&progress(self.copied_before + done));
            })
            .await
    }
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct StockImageUnpack {
    pub(crate) partition: PartitionName,
    pub(crate) stock_partition: PartitionName,
    pub(crate) parts: Vec<JobFile>,
}

impl ArchiveDecode for StockImageUnpack {
    type Decoded = WrittenBytes;

    async fn decode(
        self,
        page: &CpuStorage,
        from: DecodeStart,
    ) -> Result<WrittenBytes, ReleaseFilesError> {
        let archive = JobArchive::open(page, &self.parts).await?;
        let sink = page
            .file_from(&StoredName::Image(&self.partition).to_string(), 0)
            .await?;
        archive.unpack(
            &self.stock_partition,
            &from,
            sink,
            &|progress| page.report(progress),
            &self.partition,
        )
    }
}

async fn read_package_files<'a>(
    storage: &Storage,
    package: &mut OpenedPackage,
    stock_files: &[StockFile],
    progress: impl Fn(u64) -> Progress<'a>,
) -> Result<(), ReleaseFilesError> {
    let reading = package.reading;
    let mut done = 0;
    storage.report(&progress(done));
    for file in stock_files {
        let mut failed_attempts = 0;
        done += loop {
            let to = file.to.stored_name().to_string();
            let mut sink = HostSink::open(storage.file_from(&to, file.offset)?)?;
            let error = match package.files.copy_file(
                file.partition.as_str(),
                file.path.as_str(),
                file.sha256,
                &mut sink,
            ) {
                Ok(len) => break len,
                Err(CopyFileError::Sink(source)) => {
                    return Err(ReleaseFilesError::store_write(&to, source));
                }
                Err(CopyFileError::Package(error)) => error,
            };
            failed_attempts += 1;
            let pause = failed_request(&error)
                .and_then(|failure| pause_before_retry_millis(failure, failed_attempts));
            let Some(milliseconds) = pause else {
                return Err(reading.failure(*error));
            };
            storage
                .wait_before_retry(failed_attempts, milliseconds)
                .await?;
        };
        storage.report(&progress(done));
    }
    package.files.close_partitions();
    Ok(())
}

fn failed_request(error: &PackageError) -> Option<&TransferFailure> {
    let outermost: &(dyn Error + 'static) = error;
    let mut error_chain = iter::successors(Some(outermost), |&error| error.source());
    error_chain.find_map(|error| match error.downcast_ref::<SourceError>()? {
        SourceError::Transfer { source, .. } => source.get_ref()?.downcast_ref(),
        _ => None,
    })
}
