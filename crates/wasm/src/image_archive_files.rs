// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::rc::Rc;

use byte_io::{ByteSource, READ_PIECE_LEN, SourceCursor, to_len};
use image_archive::{ArchiveError, Decoded, ImageArchive, WalkedStarts};
use release::PartitionName;
use serde::{Deserialize, Serialize};
use sha256::{RunningDigest, Sha256Digest};
use stock_package::{CopyFileError, InodeNumber, PartitionFiles};
use tsify::Tsify;

use crate::archive_reach::ArchiveReach;
use crate::cpu_job::JobFile;
use crate::cpu_page::{CpuStorage, STORED_READ_BATCH};
use crate::packed_image::PackedImage;
use crate::progress::{Progress, ShownPercent};
use crate::release_files_failure::ReleaseFilesError;
use crate::reset_decode::DecodeStart;
use crate::stock_file_sink::StockFileSink;
use crate::stock_files::StockFile;
use crate::stored_files::StoredName;
use crate::stored_parts::StockPart;

pub(crate) struct StockArchive {
    pub(crate) archive: ImageArchive,
    pub(crate) parts: Vec<StockPart>,
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct WrittenBytes {
    pub(crate) len: u64,
    pub(crate) sha256: Sha256Digest,
}

impl StockArchive {
    pub(crate) fn job_parts(&self) -> Vec<JobFile> {
        self.parts.iter().map(StockPart::job_file).collect()
    }

    pub(crate) fn picked_files(&self) -> Option<Vec<JobFile>> {
        self.parts
            .iter()
            .map(|part| match part {
                StockPart::Picked { file, .. } => Some(file.clone()),
                StockPart::Ranged(_) => None,
            })
            .collect()
    }
}

pub(crate) struct JobArchive {
    archive: ImageArchive,
    parts: Vec<Rc<dyn ByteSource>>,
}

impl JobArchive {
    pub(crate) fn open(page: &CpuStorage, parts: &[JobFile]) -> Result<Self, ReleaseFilesError> {
        let parts = page.read_job_files(parts, JobFile::wrap_read_error)?;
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
            DecodeStart::BlockStart {
                walked: Some(starts),
            }
            | DecodeStart::Reset {
                walked: Some(starts),
                ..
            } => self.archive.image_reader_from_walk(readers, &starts),
            DecodeStart::BlockStart { walked: None } => {
                self.archive.image_reader(readers, partition_name)
            }
            DecodeStart::Reset {
                start,
                walked: None,
            } => self.archive.image_reader_from(readers, &start),
        }?
        .with_packed_piece_len(STORED_READ_BATCH);
        let image = PackedImage::of(&self.archive, partition_name, reader)?;
        let files: Vec<&StockFile> = stock_files.iter().collect();
        let _copied: u64 = copy_partition_files(
            image,
            partition,
            &files,
            async |name, offset| Ok(page.file_writer_from(name, offset)?),
            copied,
        )
        .await?;
        Ok(())
    }

    /// The decoder starts of the image of `partition` that a walk from `from` passes, `None` for
    /// an image in a block without resets of the dictionary. `walked` gets the bytes of the archive
    /// that the walk has read past `from`, each time they grow.
    pub(crate) fn walk_starts(
        &self,
        partition: &PartitionName,
        from: DecodeStart,
        walked: impl Fn(u64) + 'static,
    ) -> Result<Option<WalkedStarts>, ReleaseFilesError> {
        let start = match from {
            DecodeStart::BlockStart {
                walked: Some(starts),
            }
            | DecodeStart::Reset {
                walked: Some(starts),
                ..
            } => return Ok(Some(starts)),
            DecodeStart::BlockStart { walked: None } => {
                self.archive.block_start(partition.as_str())?
            }
            DecodeStart::Reset {
                start,
                walked: None,
            } => start,
        };
        let reach = ArchiveReach::starting_at(start.position().packed(), walked);
        Ok(self
            .archive
            .walk_starts(readers(&reach.counting(&self.parts)), &start)?)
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
                DecodeStart::BlockStart { .. } => self
                    .archive
                    .extract_image(readers, partition, sink, progress),
                DecodeStart::Reset { start, .. } => self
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

pub(crate) fn files_by_partition(
    stock_files: &[StockFile],
) -> BTreeMap<&PartitionName, Vec<&StockFile>> {
    let mut by_partition: BTreeMap<&PartitionName, Vec<&StockFile>> = BTreeMap::new();
    for file in stock_files {
        by_partition.entry(&file.partition).or_default().push(file);
    }
    by_partition
}

/// Copies each of `files`, in their order, from the filesystem of `image` right after finding it,
/// so the first file is copied before the last one is found. A file whose span the release lists
/// is opened by its inode, any other file is found by its path.
pub(crate) async fn copy_partition_files<S: StockFileSink>(
    image: PackedImage,
    partition: &PartitionName,
    files: &[&StockFile],
    sink_at: impl AsyncFn(&str, u64) -> Result<S, ReleaseFilesError>,
    copied: &dyn Fn(u64),
) -> Result<u64, ReleaseFilesError> {
    let image_file_failure = |error| ReleaseFilesError::StockImageFile(Box::new(error));
    let mut image_files = PartitionFiles::open(partition.as_str(), Rc::new(image), READ_PIECE_LEN)
        .map_err(image_file_failure)?;
    let mut done = 0;
    for file in files {
        let path = file.path.as_str();
        let found = match file.span {
            Some(span) => image_files.file_by_inode(InodeNumber::new(span.inode()), path),
            None => image_files.find_file(path),
        }
        .map_err(image_file_failure)?;
        let to = &file.to;
        let mut sink = sink_at(to, file.offset).await?;
        done += image_files
            .copy_found_file(&found, file.sha256, &mut sink)
            .map_err(|error| match error {
                CopyFileError::Sink(source) => ReleaseFilesError::store_write(to, source),
                CopyFileError::Package(error) => ReleaseFilesError::StockImageFile(error),
            })?;
        sink.write_out_held_bytes()
            .map_err(|error| ReleaseFilesError::store_write(to, error))?;
        copied(done);
    }
    Ok(done)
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
    use super::*;
    use crate::filled_ranges::StoredLayout;
    use crate::stock_part_doubles::{STORED_PART, archive_bytes, ranged_part};

    #[test]
    fn a_job_reads_a_ranged_part_by_its_stored_name_while_the_engine_worker_still_fills_it() {
        let bytes = archive_bytes();
        let archive = StockArchive {
            archive: ImageArchive::open(readers([&bytes])).unwrap(),
            parts: vec![ranged_part(bytes, StoredLayout::AtPartOffsets)],
        };

        let parts = archive.job_parts();

        assert!(
            matches!(&parts[..], [JobFile::Filling { name }] if *name == STORED_PART.to_string()),
            "{:?}",
            parts.iter().map(JobFile::name).collect::<Vec<_>>()
        );
    }
}
