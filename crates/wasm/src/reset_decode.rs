// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::iter;

use byte_io::SourceError;
use image_archive::{ArchiveError, DecoderStart, WalkedStarts};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use stock_package::PackageError;
use tsify::Tsify;

use crate::cpu_job::{CpuJob, CpuWork};
use crate::cpu_page::CpuStorage;
use crate::release_files_failure::ReleaseFilesError;

pub(crate) trait ArchiveDecode {
    type Decoded: Serialize + DeserializeOwned;
    /// The progress that the decode reports while it runs.
    type Report: DeserializeOwned;

    async fn decode(
        self,
        page: &CpuStorage,
        from: DecodeStart,
    ) -> Result<Self::Decoded, ReleaseFilesError>;
}

/// Where the decode of an image starts, with the decoder starts that a walk from there to the
/// image passed, `None` where the decode reads the chunk headers itself.
pub(crate) enum DecodeStart {
    /// The start of the block.
    BlockStart { walked: Option<WalkedStarts> },
    /// A reset of the dictionary that the reset search found.
    Reset {
        start: DecoderStart,
        walked: Option<WalkedStarts>,
    },
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct FromBlockStart<W> {
    /// `None` for parts that the engine read without a walk.
    pub(crate) walked: Option<WalkedStarts>,
    pub(crate) work: W,
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct FromReset<W> {
    pub(crate) start: DecoderStart,
    /// `None` where the decode reads the chunk headers from `start` itself.
    pub(crate) walked: Option<WalkedStarts>,
    pub(crate) work: W,
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) enum ResetDecode<T> {
    Decoded(T),
    NoResetHere,
}

impl<W> CpuWork for FromBlockStart<W>
where
    W: ArchiveDecode,
    Self: Into<CpuJob>,
{
    type Reply = W::Decoded;
    type Report = W::Report;

    async fn run(self, page: &CpuStorage) -> Result<Self::Reply, ReleaseFilesError> {
        let from = DecodeStart::BlockStart {
            walked: self.walked,
        };
        self.work.decode(page, from).await
    }
}

impl<W> CpuWork for FromReset<W>
where
    W: ArchiveDecode,
    Self: Into<CpuJob>,
{
    type Reply = ResetDecode<W::Decoded>;
    type Report = W::Report;

    async fn run(self, page: &CpuStorage) -> Result<Self::Reply, ReleaseFilesError> {
        let from = DecodeStart::Reset {
            start: self.start,
            walked: self.walked,
        };
        reset_decode_of(self.work.decode(page, from).await)
    }
}

fn reset_decode_of<T>(
    decoded: Result<T, ReleaseFilesError>,
) -> Result<ResetDecode<T>, ReleaseFilesError> {
    match decoded {
        Err(error) if decodes_from_no_reset(&error) => Ok(ResetDecode::NoResetHere),
        decoded => decoded.map(ResetDecode::Decoded),
    }
}

fn decodes_from_no_reset(error: &ReleaseFilesError) -> bool {
    match error {
        ReleaseFilesError::ImageArchive(error) => {
            matches!(
                **error,
                ArchiveError::ImageDiffers { .. } | ArchiveError::Data(_)
            )
        }
        ReleaseFilesError::StockImageFile(error) => {
            matches!(**error, PackageError::Filesystem { .. }) || is_undecodable(&**error)
        }
        _ => false,
    }
}

fn is_undecodable(error: &(dyn Error + 'static)) -> bool {
    iter::successors(Some(error), |&error| error.source()).any(|error| {
        matches!(
            error.downcast_ref::<SourceError>(),
            Some(SourceError::Decode { .. })
        )
    })
}

#[cfg(test)]
mod tests {
    use std::io;

    use fs_read::FsReadError;
    use sha256::Sha256Digest;

    use super::*;

    fn stock_image_file(error: PackageError) -> ReleaseFilesError {
        ReleaseFilesError::StockImageFile(Box::new(error))
    }

    fn file_read(source: SourceError) -> ReleaseFilesError {
        stock_image_file(PackageError::FileRead {
            partition: "vendor".to_owned(),
            path: "etc/firmware.bin".to_owned(),
            source,
        })
    }

    #[test]
    fn bytes_that_do_not_decode_from_a_start_mean_that_no_reset_is_there() {
        let undecodable = [
            ReleaseFilesError::ImageArchive(Box::new(ArchiveError::Data(io::Error::other("bad")))),
            file_read(SourceError::Decode {
                range: 0..4,
                source: io::Error::other("bad"),
            }),
            stock_image_file(PackageError::Filesystem {
                partition: "vendor".to_owned(),
                source: FsReadError::MissingSymlinkTarget,
            }),
        ];

        for error in undecodable {
            assert!(matches!(
                reset_decode_of::<()>(Err(error)),
                Ok(ResetDecode::NoResetHere)
            ));
        }
    }

    #[test]
    fn a_missing_or_different_stock_file_and_an_unreadable_part_end_the_search_as_they_are() {
        let ending = [
            stock_image_file(PackageError::FileMissing {
                partition: "vendor".to_owned(),
                path: "etc/firmware.bin".to_owned(),
            }),
            stock_image_file(PackageError::FileMismatch {
                partition: "vendor".to_owned(),
                path: "etc/firmware.bin".to_owned(),
                expected: Sha256Digest::of(b"listed"),
                found: Sha256Digest::of(b"found"),
            }),
            file_read(SourceError::Io(io::Error::other("gone"))),
        ];

        for error in ending {
            assert!(matches!(
                reset_decode_of::<()>(Err(error)),
                Err(ReleaseFilesError::StockImageFile(_))
            ));
        }
        assert!(matches!(
            reset_decode_of(Ok(())),
            Ok(ResetDecode::Decoded(()))
        ));
    }
}
