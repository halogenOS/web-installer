// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::rc::Rc;

use byte_io::{ByteSource, READ_PIECE_LEN, SourceCursor, to_len};
use image_archive::{ArchiveError, Decoded, ImageArchive};
use release::{PartitionName, SourceIndex, StockPackage, StockPackageAddress};
use serde::{Deserialize, Serialize};
use sha256::{RunningDigest, Sha256Digest};
use stock_package::{CopyFileError, PartitionFile, PartitionFiles};
use tsify::Tsify;

use crate::cpu_job::JobFile;
use crate::cpu_page::CpuStorage;
use crate::filled_ranges::FilledRanges;
use crate::host_source::HostSource;
use crate::mirrored_part::MirroredPart;
use crate::packed_image::PackedImage;
use crate::page::Storage;
use crate::progress::{Progress, ShownPercent};
use crate::release_files_failure::ReleaseFilesError;
use crate::reset_decode::DecodeStart;
use crate::stock_files::StockFile;
use crate::stock_firmware_picks::PickedParts;
use crate::stored_files::{StoredFileUnreadable, StoredName, create_stored_file};

pub(crate) struct StockArchive {
    pub(crate) archive: ImageArchive,
    pub(crate) parts: Vec<StockPart>,
}

pub(crate) enum StockPart {
    Picked {
        bytes: Rc<dyn ByteSource>,
        file: JobFile,
    },
    Ranged {
        bytes: Rc<dyn ByteSource>,
        download: PartDownload,
    },
}

pub(crate) struct PartDownload {
    pub(crate) address: StockPackageAddress,
    pub(crate) stored: String,
    pub(crate) filled: FilledRanges,
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct WrittenBytes {
    pub(crate) len: u64,
    pub(crate) sha256: Sha256Digest,
}

impl StockPart {
    pub(crate) fn bytes(&self) -> &Rc<dyn ByteSource> {
        match self {
            Self::Picked { bytes, .. } | Self::Ranged { bytes, .. } => bytes,
        }
    }
}

impl StockArchive {
    pub(crate) fn job_parts(&self) -> Vec<JobFile> {
        self.parts
            .iter()
            .map(|part| match part {
                StockPart::Picked { file, .. } => file.clone(),
                StockPart::Ranged { download, .. } => JobFile::Filling {
                    name: download.stored.clone(),
                },
            })
            .collect()
    }

    pub(crate) fn picked_files(&self) -> Option<Vec<JobFile>> {
        self.parts
            .iter()
            .map(|part| match part {
                StockPart::Picked { file, .. } => Some(file.clone()),
                StockPart::Ranged { .. } => None,
            })
            .collect()
    }
}

pub(crate) struct JobArchive {
    archive: ImageArchive,
    parts: Vec<Rc<dyn ByteSource>>,
}

impl JobArchive {
    pub(crate) async fn open(
        page: &CpuStorage,
        parts: &[JobFile],
    ) -> Result<Self, ReleaseFilesError> {
        let parts = page
            .read_job_files(parts, |part, source| match part {
                JobFile::File { name, .. } => ReleaseFilesError::PickedRead {
                    name: name.clone(),
                    source,
                },
                JobFile::Filling { name } => StoredFileUnreadable {
                    name: name.clone(),
                    source,
                }
                .into(),
            })
            .await?;
        let archive = ImageArchive::open(readers(&parts))?;
        Ok(Self { archive, parts })
    }

    pub(crate) async fn read_files(
        &self,
        page: &CpuStorage,
        partition: &PartitionName,
        stock_files: &[StockFile],
        from: DecodeStart,
        copied: &dyn Fn(u64),
    ) -> Result<(), ReleaseFilesError> {
        let (readers, partition_name) = (readers(&self.parts), partition.as_str());
        let reader = match from {
            DecodeStart::BlockStart => self.archive.image_reader(readers, partition_name),
            DecodeStart::Walked(starts) => self.archive.image_reader_from_walk(readers, &starts),
            DecodeStart::Reset(start) => self.archive.image_reader_from(readers, &start),
        }?;
        let image = PackedImage::of(&self.archive, partition_name, reader)?;
        let files: Vec<&StockFile> = stock_files.iter().collect();
        let _copied: u64 = copy_partition_files(
            image,
            partition,
            &files,
            async |name, offset| Ok(page.file_from(name, offset).await?),
            copied,
        )
        .await?;
        Ok(())
    }

    pub(crate) fn unpack(
        &self,
        partition: &PartitionName,
        from: &DecodeStart,
        sink: impl Write,
        report: &dyn Fn(&Progress<'_>),
        built: &PartitionName,
    ) -> Result<WrittenBytes, ReleaseFilesError> {
        write_image(sink, report, built, |sink, progress| {
            let (readers, partition) = (readers(&self.parts), partition.as_str());
            match from {
                DecodeStart::BlockStart | DecodeStart::Walked(_) => self
                    .archive
                    .extract_image(readers, partition, sink, progress),
                DecodeStart::Reset(start) => self
                    .archive
                    .extract_image_from(readers, start, sink, progress),
            }
        })
    }
}

fn readers<'p>(parts: impl IntoIterator<Item = &'p Rc<dyn ByteSource>>) -> Vec<SourceCursor> {
    parts
        .into_iter()
        .map(|part| SourceCursor::new(Rc::clone(part)))
        .collect()
}

pub(crate) async fn open_image_archive(
    storage: &Storage,
    source: SourceIndex,
    parts: &[StockPackage],
    picked: &PickedParts,
) -> Result<StockArchive, ReleaseFilesError> {
    let mut stock_parts = Vec::with_capacity(parts.len());
    let mut header_sources = Vec::with_capacity(parts.len());
    for (index, part) in parts.iter().enumerate() {
        let (header_source, stock_part) = match picked.part(index) {
            Some(picked) => (
                Rc::clone(&picked.bytes),
                StockPart::Picked {
                    bytes: Rc::clone(&picked.bytes),
                    file: picked.job_file(),
                },
            ),
            None => store_ranged_part(storage, source, index, part.clone()).await?,
        };
        header_sources.push(SourceCursor::new(header_source));
        stock_parts.push(stock_part);
    }
    let archive = StockArchive {
        archive: ImageArchive::open(header_sources)?,
        parts: stock_parts,
    };
    if archive.picked_files().is_some() {
        storage.report(&Progress::StockFirmwareChecked);
    }
    Ok(archive)
}

async fn store_ranged_part(
    storage: &Storage,
    source: SourceIndex,
    index: usize,
    part: StockPackage,
) -> Result<(Rc<dyn ByteSource>, StockPart), ReleaseFilesError> {
    let stored = StoredName::StockPart {
        source,
        part: index,
    }
    .to_string();
    create_stored_file(storage, &stored, part.size).await?;
    let remote = HostSource::open(storage.remote_file(part.address.as_str(), part.size)?)
        .map_err(ReleaseFilesError::archive_unreadable)?;
    let header = MirroredPart::new(remote, storage.clone(), stored.clone());
    let part = StockPart::Ranged {
        bytes: Rc::new(storage.open_stored(&stored)?),
        download: PartDownload {
            address: part.address,
            stored,
            filled: FilledRanges::default(),
        },
    };
    Ok((Rc::new(header), part))
}

pub(crate) fn files_by_partition(
    stock_files: &[StockFile],
) -> BTreeMap<&PartitionName, Vec<&StockFile>> {
    let mut by_partition: BTreeMap<&PartitionName, Vec<&StockFile>> = BTreeMap::new();
    for file in stock_files {
        by_partition.entry(&file.partition).or_default().push(file);
    }
    by_partition
}

pub(crate) async fn copy_partition_files<S: Write>(
    image: PackedImage,
    partition: &PartitionName,
    files: &[&StockFile],
    sink_at: impl AsyncFn(&str, u64) -> Result<S, ReleaseFilesError>,
    copied: &dyn Fn(u64),
) -> Result<u64, ReleaseFilesError> {
    let mut image_files = PartitionFiles::open(partition.as_str(), Rc::new(image), READ_PIECE_LEN)
        .map_err(|error| ReleaseFilesError::StockImageFile(Box::new(error)))?;
    let mut done = 0;
    for (found, file) in find_in_disk_order(&image_files, files)? {
        let to = file.to.stored_name().to_string();
        let mut sink = sink_at(&to, file.offset).await?;
        done += image_files
            .copy_found_file(&found, file.sha256, &mut sink)
            .map_err(|error| match error {
                CopyFileError::Sink(source) => ReleaseFilesError::store_write(&to, source),
                CopyFileError::Package(error) => ReleaseFilesError::StockImageFile(error),
            })?;
        copied(done);
    }
    Ok(done)
}

fn find_in_disk_order<'f>(
    image_files: &PartitionFiles,
    files: &[&'f StockFile],
) -> Result<Vec<(PartitionFile, &'f StockFile)>, ReleaseFilesError> {
    let mut found = files
        .iter()
        .map(|&file| {
            let image_file_failure = |error| ReleaseFilesError::StockImageFile(Box::new(error));
            let found = image_files
                .find_file(file.path.as_str())
                .map_err(image_file_failure)?;
            let start = image_files.data_start(&found).map_err(image_file_failure)?;
            Ok((start, found, file))
        })
        .collect::<Result<Vec<_>, ReleaseFilesError>>()?;
    found.sort_by_key(|(start, ..)| (start.is_none(), *start));
    Ok(found
        .into_iter()
        .map(|(_, found, file)| (found, file))
        .collect())
}

pub(crate) fn write_image(
    sink: impl Write,
    report: &dyn Fn(&Progress<'_>),
    built: &PartitionName,
    extraction: impl FnOnce(&mut dyn Write, &mut dyn FnMut(Decoded)) -> Result<u64, ArchiveError>,
) -> Result<WrittenBytes, ReleaseFilesError> {
    let name = StoredName::Image(built).to_string();
    let mut written = WrittenDigest {
        sink,
        len: 0,
        digest: RunningDigest::default(),
    };
    let mut shown = ShownPercent::default();
    let _written: u64 = extraction(&mut written, &mut |decoded| {
        if shown.advances_to(decoded.done, decoded.total) {
            report(&Progress::UnpackingStockImage {
                partition: built.as_str(),
                done: decoded.done,
                total: decoded.total,
            });
        }
    })
    .map_err(|error| match error {
        ArchiveError::Write(source) => ReleaseFilesError::store_write(&name, source),
        error => error.into(),
    })?;
    written
        .flush()
        .map_err(|source| ReleaseFilesError::store_write(&name, source))?;
    Ok(WrittenBytes {
        len: written.len,
        sha256: written.digest.finish(),
    })
}

struct WrittenDigest<W> {
    sink: W,
    len: u64,
    digest: RunningDigest,
}

impl<W: Write> Write for WrittenDigest<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let taken = self.sink.write(bytes)?;
        self.digest.update(&bytes[..taken]);
        self.len += to_len(taken);
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.sink.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use byte_io::MemorySource;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};

    use super::*;

    const STORED: &str = "stock-0-part-0.7z";

    fn ranged_archive() -> StockArchive {
        let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
        let _entries = writer
            .push_archive_entries(
                vec![ArchiveEntry::new_file("vendor.img")],
                vec![SourceReader::new(&[7; 4096][..])],
            )
            .unwrap();
        let bytes: Rc<dyn ByteSource> =
            Rc::new(MemorySource::new(writer.finish().unwrap().into_inner()));
        StockArchive {
            archive: ImageArchive::open(readers([&bytes])).unwrap(),
            parts: vec![StockPart::Ranged {
                bytes,
                download: PartDownload {
                    address: "https://stock.example/firmware.7z".parse().unwrap(),
                    stored: STORED.to_owned(),
                    filled: FilledRanges::default(),
                },
            }],
        }
    }

    #[test]
    fn a_job_reads_a_ranged_part_by_its_stored_name_while_the_engine_worker_still_fills_it() {
        let parts = ranged_archive().job_parts();

        assert!(
            matches!(&parts[..], [JobFile::Filling { name }] if name == STORED),
            "{:?}",
            parts.iter().map(JobFile::name).collect::<Vec<_>>()
        );
    }
}
