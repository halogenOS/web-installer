// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::mem;
use std::ops::Range;
use std::rc::Rc;
use std::slice;

use byte_io::ByteSource;
use release::{Image, ImagePath, PartitionName, SourceIndex, StockSpan};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use stock_package::{CopyFileError, PackageFiles};
use tsify::Tsify;

use crate::archive_ranges::{open_image_archive, read_archive_files, unpack_from_ranges};
use crate::cpu_job::{CpuWork, JobFile, run_on_cpu};
use crate::cpu_page::CpuStorage;
use crate::firmware_source::FirmwareSource;
use crate::image_archive_files::{JobArchive, StockArchive, WrittenBytes};
use crate::kept_stores::KeptStores;
use crate::page::{JobProgress, Storage};
use crate::progress::Progress;
use crate::release_files_failure::{PackageReading, ReleaseFilesError};
use crate::reset_decode::{ArchiveDecode, DecodeStart};
use crate::stock_file_sink::StockFileSink;
use crate::stock_firmware_picks::PickedParts;
use crate::stored_files::{StoredName, create_stored_file};
use crate::stored_parts::{JobPart, StockPart, drop_part_records_on_difference, fill_parts};
use crate::stored_reads::{
    MissedBytes, PartiallyStoredPart, StoredRead, merge_ranges, read_in_rounds,
};

pub(crate) enum OpenedFirmware {
    OtaPackage(StockPart),
    ImageArchive(Box<StockArchive>),
}

pub(crate) async fn open_stock_firmware(
    storage: &Storage,
    kept: &KeptStores,
    index: SourceIndex,
    source: FirmwareSource<'_>,
    picked: &PickedParts,
) -> Result<OpenedFirmware, ReleaseFilesError> {
    Ok(match source {
        FirmwareSource::OtaPackage(_) => OpenedFirmware::OtaPackage(
            StockPart::open(storage, kept, picked.part(0), source, index, 0).await?,
        ),
        FirmwareSource::ImageArchive(_) => OpenedFirmware::ImageArchive(Box::new(
            open_image_archive(storage, kept, index, source, picked).await?,
        )),
    })
}

impl OpenedFirmware {
    pub(crate) async fn read_files(
        &self,
        storage: &Storage,
        built: &PartitionName,
        stock_files: &[StockFile],
    ) -> Result<(), ReleaseFilesError> {
        let read = match self {
            Self::OtaPackage(package) => {
                read_package_files(storage, package, built, stock_files).await
            }
            Self::ImageArchive(archive) => {
                read_archive_files(storage, archive, built, stock_files).await
            }
        };
        drop_part_records_on_difference(self.parts(), read).await
    }

    /// Unpacks the stock image of `stock_partition` into the stored image of `partition`, which
    /// the release lists as `image`.
    pub(crate) async fn unpack_image(
        &self,
        storage: &Storage,
        partition: &PartitionName,
        stock_partition: &PartitionName,
        image: &Image,
    ) -> Result<(), ReleaseFilesError> {
        let Self::ImageArchive(archive) = self else {
            unreachable!("Release::new accepts whole images only from image archives")
        };
        let unpacked = unpack_listed_image(storage, archive, partition, stock_partition, image);
        drop_part_records_on_difference(&archive.parts, unpacked.await).await
    }

    fn parts(&self) -> &[StockPart] {
        match self {
            Self::OtaPackage(package) => slice::from_ref(package),
            Self::ImageArchive(archive) => &archive.parts,
        }
    }
}

async fn unpack_listed_image(
    storage: &Storage,
    archive: &StockArchive,
    partition: &PartitionName,
    stock_partition: &PartitionName,
    image: &Image,
) -> Result<(), ReleaseFilesError> {
    let name = StoredName::Image(partition).to_string();
    let len = archive.archive.image_len(stock_partition.as_str())?;
    create_stored_file(storage, &name, len).await?;
    let written = unpack_from_ranges(storage, archive, stock_partition, partition).await?;
    if written.len != image.size() || written.sha256 != image.sha256() {
        return Err(ReleaseFilesError::ImageDiffers {
            partition: partition.clone(),
            listed: image.sha256(),
            found: written.sha256,
        });
    }
    Ok(())
}

pub(crate) fn total_size(stock_files: &[StockFile]) -> u64 {
    stock_files.iter().map(|file| file.size).sum()
}

fn reading_stock_files<'a>(
    built: &'a PartitionName,
    total: u64,
) -> impl Fn(u64) -> Progress<'a> + use<'a> {
    move |done| {
        Progress::ReadingStockFiles(StockFilesCopied {
            partition: built.clone(),
            done,
            total,
        })
    }
}

/// How many bytes of the stock files of the built image of `partition` are copied, of `total`.
#[derive(Debug, Deserialize, Serialize, Tsify)]
pub(crate) struct StockFilesCopied {
    pub(crate) partition: PartitionName,
    pub(crate) done: u64,
    pub(crate) total: u64,
}

async fn read_package_files(
    storage: &Storage,
    package: &StockPart,
    built: &PartitionName,
    stock_files: &[StockFile],
) -> Result<(), ReleaseFilesError> {
    let total = total_size(stock_files);
    copy_package_files_in_rounds(
        stock_files.to_vec(),
        async |files| {
            let read = PackageFilesRead {
                built: built.clone(),
                package: package.job_part(),
                reading: package.package_reading(),
                copied_before: total - total_size(&files),
                total,
                files,
            };
            run_on_cpu(storage, read).await
        },
        async |ranges| fill_parts(storage, slice::from_ref(package), ranges).await,
    )
    .await
}

async fn copy_package_files_in_rounds(
    files: Vec<StockFile>,
    mut copy_round: impl AsyncFnMut(Vec<StockFile>) -> Result<PackageFilesCopy, ReleaseFilesError>,
    fill: impl AsyncFnMut(Vec<Range<u64>>) -> Result<(), ReleaseFilesError>,
) -> Result<(), ReleaseFilesError> {
    let mut left = files;
    read_in_rounds(
        async || {
            Ok(match copy_round(mem::take(&mut left)).await? {
                PackageFilesCopy::Copied => StoredRead::Done(()),
                PackageFilesCopy::Needs {
                    ranges,
                    left: not_copied,
                } => {
                    left = not_copied;
                    StoredRead::Missing(ranges)
                }
            })
        },
        fill,
    )
    .await
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct PackageFilesRead {
    built: PartitionName,
    package: JobPart,
    reading: PackageReading,
    files: Vec<StockFile>,
    copied_before: u64,
    total: u64,
}

#[derive(Debug, Deserialize, PartialEq, Serialize, Tsify)]
pub(crate) enum PackageFilesCopy {
    Copied,
    Needs {
        ranges: Vec<Range<u64>>,
        left: Vec<StockFile>,
    },
}

impl CpuWork for PackageFilesRead {
    type Reply = PackageFilesCopy;
    type Report = JobProgress;

    async fn run(self, page: &CpuStorage) -> Result<PackageFilesCopy, ReleaseFilesError> {
        let Self {
            built,
            package,
            reading,
            files,
            copied_before,
            total,
        } = self;
        let missed = MissedBytes::default();
        let part = Rc::new(package.open(page, missed.clone())?);
        let progress = reading_stock_files(&built, total);
        copy_package_files(
            part,
            &missed,
            reading,
            files,
            async |name, offset| Ok(page.file_writer_from(name, offset)?),
            &|done| page.report(&progress(copied_before + done)),
        )
        .await
    }
}

async fn copy_package_files<S: StockFileSink>(
    part: Rc<PartiallyStoredPart>,
    missed: &MissedBytes,
    reading: PackageReading,
    files: Vec<StockFile>,
    sink_at: impl AsyncFn(&str, u64) -> Result<S, ReleaseFilesError>,
    copied: &dyn Fn(u64),
) -> Result<PackageFilesCopy, ReleaseFilesError> {
    let source: Rc<dyn ByteSource> = part.clone();
    let mut package = match missed
        .resolve_read(PackageFiles::open(source))
        .map_err(|error| reading.failure(error))?
    {
        StoredRead::Done(package) => package,
        StoredRead::Missing(ranges) => {
            return Ok(PackageFilesCopy::Needs {
                ranges,
                left: files,
            });
        }
    };
    let (mut done, mut needed, mut left) = (0, Vec::new(), Vec::new());
    copied(done);
    for file in files {
        match copy_package_file(&mut package, &part, missed, &file, reading, &sink_at).await? {
            StoredRead::Done(len) => {
                done += len;
                copied(done);
            }
            StoredRead::Missing(ranges) => {
                needed.extend(ranges);
                left.push(file);
            }
        }
    }
    Ok(if left.is_empty() {
        PackageFilesCopy::Copied
    } else {
        PackageFilesCopy::Needs {
            ranges: merge_ranges(needed),
            left,
        }
    })
}

async fn copy_package_file<S: StockFileSink>(
    package: &mut PackageFiles,
    part: &PartiallyStoredPart,
    missed: &MissedBytes,
    file: &StockFile,
    reading: PackageReading,
    sink_at: &impl AsyncFn(&str, u64) -> Result<S, ReleaseFilesError>,
) -> Result<StoredRead<u64>, ReleaseFilesError> {
    let found = missed
        .resolve_read(package.find_file(file.partition.as_str(), file.path.as_str()))
        .map_err(|error| reading.failure(error))?;
    let found = match found {
        StoredRead::Done(found) => found,
        StoredRead::Missing(ranges) => return Ok(StoredRead::Missing(ranges)),
    };
    let missing = part.missing_from(found.package_ranges());
    if !missing.is_empty() {
        return Ok(StoredRead::Missing(missing));
    }
    let to = &file.to;
    let mut sink = sink_at(to, file.offset).await?;
    let copied = match missed.resolve_read(package.copy_found_file(&found, file.sha256, &mut sink))
    {
        Ok(copied) => copied,
        Err(CopyFileError::Sink(source)) => return Err(ReleaseFilesError::store_write(to, source)),
        Err(CopyFileError::Package(error)) => return Err(reading.failure(*error)),
    };
    sink.write_out_held_bytes()
        .map_err(|error| ReleaseFilesError::store_write(to, error))?;
    Ok(copied)
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, Tsify)]
pub(crate) struct StockFile {
    pub(crate) partition: PartitionName,
    pub(crate) path: ImagePath,
    pub(crate) sha256: Sha256Digest,
    pub(crate) size: u64,
    /// The name of the stored file of the store that the file is copied into.
    pub(crate) to: String,
    pub(crate) offset: u64,
    /// Where the file lies in the image of its stock partition, `None` where the release does not
    /// list it.
    pub(crate) span: Option<StockSpan>,
}

/// The copy of `files`, in their order, from the stock image of `partition`, which reports the
/// bytes it copied of them for the built image `built`.
#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct StockFilesRead {
    pub(crate) built: PartitionName,
    pub(crate) parts: Vec<JobFile>,
    pub(crate) partition: PartitionName,
    pub(crate) files: Vec<StockFile>,
}

impl ArchiveDecode for StockFilesRead {
    type Decoded = ();
    type Report = StockFilesCopied;

    async fn decode(self, page: &CpuStorage, from: DecodeStart) -> Result<(), ReleaseFilesError> {
        let archive = JobArchive::open(page, &self.parts)?;
        let progress = reading_stock_files(&self.built, total_size(&self.files));
        page.report(&progress(0));
        archive
            .read_files(page, &self.partition, &self.files, from, &|done| {
                page.report(&progress(done));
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
    type Report = JobProgress;

    async fn decode(
        self,
        page: &CpuStorage,
        from: DecodeStart,
    ) -> Result<WrittenBytes, ReleaseFilesError> {
        let archive = JobArchive::open(page, &self.parts)?;
        let sink = page.image_writer(&self.partition)?;
        archive.unpack(
            &self.stock_partition,
            &from,
            sink,
            &|progress| page.report(progress),
            &self.partition,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::{self, Write};

    use byte_io::{MemorySource, to_len};
    use futures_util::FutureExt;
    use stock_package::testing::{FILE_NAME, PARTITION, file_content, package};

    use super::*;
    use crate::filled_ranges::StoredLayout;
    use crate::stock_part_doubles::{fill_as_downloaded, filled_ranges, ranged_part};
    use crate::stored_files::StoreFile;

    #[derive(Clone, Default)]
    struct CopiedBytes(Rc<RefCell<Vec<u8>>>);

    impl Write for CopiedBytes {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl StockFileSink for CopiedBytes {
        fn write_out_held_bytes(self) -> io::Result<()> {
            Ok(())
        }
    }

    fn stock_file(path: &str) -> StockFile {
        let content = file_content();
        StockFile {
            partition: PARTITION.parse().unwrap(),
            path: path.parse().unwrap(),
            sha256: Sha256Digest::of(&content),
            size: to_len(content.len()),
            to: StoredName::SharedStore(StoreFile::First).to_string(),
            offset: 0,
            span: None,
        }
    }

    fn copy_round(
        package: &StockPart,
        files: Vec<StockFile>,
        copied: &CopiedBytes,
    ) -> Result<PackageFilesCopy, ReleaseFilesError> {
        let missed = MissedBytes::default();
        copy_package_files(
            Rc::new(package.view(missed.clone())),
            &missed,
            package.package_reading(),
            files,
            async |_name, _offset| Ok(copied.clone()),
            &|_done| (),
        )
        .now_or_never()
        .expect("a copy from memory never waits")
    }

    fn package_ranges_of(path: &str) -> Vec<Range<u64>> {
        let mut files = PackageFiles::open(Rc::new(MemorySource::new(package()))).unwrap();
        files
            .find_file(PARTITION, path)
            .unwrap()
            .package_ranges()
            .to_vec()
    }

    #[test]
    fn the_files_of_a_package_read_by_address_are_copied_once_the_rounds_filled_what_each_missed() {
        let package = ranged_part(
            Rc::new(MemorySource::new(package())),
            StoredLayout::AtPartOffsets,
        );
        let copied = CopiedBytes::default();
        let mut fills = 0;

        copy_package_files_in_rounds(
            vec![stock_file(FILE_NAME)],
            async |files| copy_round(&package, files, &copied),
            async |ranges| {
                fills += 1;
                for range in &ranges {
                    fill_as_downloaded(filled_ranges(&package), range);
                }
                Ok(())
            },
        )
        .now_or_never()
        .expect("a round in memory never waits")
        .unwrap();

        assert_eq!(*copied.0.borrow(), file_content());
        assert_ne!(fills, 0);
    }

    #[test]
    fn a_file_whose_listed_ranges_the_part_lacks_is_left_for_the_next_round_without_a_copy() {
        let bytes = package();
        let len = to_len(bytes.len());
        let package = ranged_part(
            Rc::new(MemorySource::new(bytes)),
            StoredLayout::AtPartOffsets,
        );
        let lacked = package_ranges_of(FILE_NAME)[1].clone();
        fill_as_downloaded(filled_ranges(&package), &(0..lacked.start));
        fill_as_downloaded(filled_ranges(&package), &(lacked.end..len));
        let copied = CopiedBytes::default();

        let round = copy_round(&package, vec![stock_file(FILE_NAME)], &copied).unwrap();

        assert_eq!(
            round,
            PackageFilesCopy::Needs {
                ranges: vec![lacked],
                left: vec![stock_file(FILE_NAME)],
            }
        );
        assert!(copied.0.borrow().is_empty());
    }

    #[test]
    fn a_file_that_a_held_package_lacks_fails_with_the_way_the_package_is_read() {
        let bytes = package();
        let len = to_len(bytes.len());
        let package = ranged_part(
            Rc::new(MemorySource::new(bytes)),
            StoredLayout::AtPartOffsets,
        );
        fill_as_downloaded(filled_ranges(&package), &(0..len));

        let round = copy_round(
            &package,
            vec![stock_file("missing")],
            &CopiedBytes::default(),
        );

        assert!(
            matches!(
                &round,
                Err(ReleaseFilesError::StockPackage {
                    reading: PackageReading::Address,
                    source,
                }) if matches!(**source, stock_package::PackageError::FileMissing { .. })
            ),
            "{round:?}"
        );
    }
}
