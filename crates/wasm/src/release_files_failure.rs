// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::borrow::Cow;
use std::error::Error;
use std::{fmt, io, iter};

use byte_io::SourceError;
use failure_text::cause_sentence;
use image_archive::ArchiveError;
use image_build::ImageBuildError;
use release::{PartitionName, ReleaseError, ReleaseFile};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use stock_package::PackageError;
use tsify::Tsify;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::host::HostFailure;
use crate::page_failure::REPORT_DEFECT;
use crate::pick_refusal::PickReadFault;
use crate::remote_file::RemoteFile;
use crate::retry::TransferFailure;
use crate::shown_size::ShownSize;
use crate::stored_files::StoredFileUnreadable;
use crate::stored_parts::RangeEndedEarly;

pub(crate) const FREE_STORAGE: &str =
    "Free space on this computer, or leave private browsing if you are using it, then try again.";

const RELOAD: &str =
    "Reload this page and try again. Report the message above to us if it happens a second time.";

#[derive(Debug)]
pub(crate) enum ReleaseFilesError {
    Page(HostFailure),
    ReleasesFetch {
        failure: TransferFailure,
    },
    ReleasesUnreadable {
        source: serde_json::Error,
    },
    ReleaseMissing,
    AssetMissing {
        release: String,
        name: String,
    },
    Release {
        release: String,
        source: ReleaseError,
    },
    Fetch {
        file: RemoteFile,
        failure: TransferFailure,
    },
    StockPackage {
        reading: PackageReading,
        source: Box<PackageError>,
    },
    PickedRead {
        name: String,
        source: SourceError,
    },
    ImageArchive(Box<ArchiveError>),
    RangeEndedEarly(RangeEndedEarly),
    StockImageFile(Box<PackageError>),
    FileDiffers(Box<FileDifference>),
    Stored(StoredFileUnreadable),
    StoreWrite {
        name: String,
        source: io::Error,
    },
    Build {
        partition: PartitionName,
        source: ImageBuildError,
    },
    ImageDiffers {
        partition: PartitionName,
        listed: Sha256Digest,
        found: Sha256Digest,
    },
    FileNotInStore {
        partition: PartitionName,
        sha256: Sha256Digest,
    },
    OnCpu(CpuFailure),
    /// A failure that found differing bytes in stores that held bytes of an earlier run, whose
    /// records the run dropped.
    HeldBytesDiffer(Box<ReleaseFilesError>),
    /// A failure that found differing bytes in stores, one of whose records cannot be removed.
    RecordNotDropped {
        failure: Box<ReleaseFilesError>,
        record: String,
        removal: HostFailure,
    },
}

/// What a failure tells of the stored bytes that it read.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, Tsify)]
pub(crate) enum ReadFault {
    /// The bytes cannot be read, and may be read on another try.
    Unreadable,
    /// The bytes differ from those that the release lists, and read the same on another try.
    BytesDiffer,
    /// The failure did not come from the bytes read.
    Other,
}

#[derive(Debug, Deserialize, Serialize, Tsify)]
pub(crate) struct CpuFailure {
    cause: String,
    next_step: NextStep,
    read_fault: ReadFault,
}

impl CpuFailure {
    pub(crate) fn of(failure: &ReleaseFilesError) -> Self {
        Self {
            cause: cause_sentence(failure),
            next_step: failure.next(),
            read_fault: failure.read_fault(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Tsify)]
#[serde(tag = "kind")]
pub(crate) enum NextStep {
    FreeStorage,
    Reload,
    ChooseReleaseAgain,
    ChooseSamePackage,
    DownloadPackageAgain,
    ChooseSameFile,
    ChooseDownloadedFiles,
    DownloadAskedAgain { asked: String },
    DownloadAgainOfSize { len: u64 },
    ChoosePickAgain,
    ReportDefect,
    ReportText,
}

#[wasm_bindgen(typescript_custom_section)]
const NEXT_STEP_KIND_DECLARATION: &str = r#"export type NextStepKind = NextStep["kind"];"#;

impl NextStep {
    pub(crate) fn text(&self) -> Cow<'static, str> {
        match self {
            Self::FreeStorage => FREE_STORAGE.into(),
            Self::Reload => RELOAD.into(),
            Self::ChooseReleaseAgain => "Reload the page, then choose a release again.".into(),
            Self::ChooseSamePackage => {
                "Choose the same stock package on your next try. No new download is needed.".into()
            }
            Self::DownloadPackageAgain => {
                "On your next try, download the stock package again from the link and choose \
                 the new file."
                    .into()
            }
            Self::ChooseSameFile => "Choose the same file on your next try.".into(),
            Self::ChooseDownloadedFiles => {
                "Choose the files you downloaded from the links above.".into()
            }
            Self::DownloadAskedAgain { asked } => {
                format!("Download {asked} again from its link above, then choose the new file.")
                    .into()
            }
            &Self::DownloadAgainOfSize { len } => format!(
                "Download again each file of {} that still has a link above, then choose the new \
                 files.",
                ShownSize(len)
            )
            .into(),
            Self::ChoosePickAgain => "Choose this file again in the file dialog.".into(),
            Self::ReportDefect => REPORT_DEFECT.into(),
            Self::ReportText => "Report this text to us.".into(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct FileDifference {
    pub(crate) file: RemoteFile,
    pub(crate) listed: Sha256Digest,
    pub(crate) listed_size: u64,
    pub(crate) found: Sha256Digest,
    pub(crate) found_size: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Tsify)]
pub(crate) enum PackageReading {
    Address,
    PickedFile,
}

impl PackageReading {
    pub(crate) fn failure(self, source: PackageError) -> ReleaseFilesError {
        ReleaseFilesError::StockPackage {
            reading: self,
            source: Box::new(source),
        }
    }

    fn next_step(self, fault: ReadFault) -> NextStep {
        match (self, fault == ReadFault::Unreadable) {
            (Self::Address, true) => NextStep::Reload,
            (Self::Address, false) => NextStep::ReportText,
            (Self::PickedFile, true) => NextStep::ChooseSamePackage,
            (Self::PickedFile, false) => NextStep::DownloadPackageAgain,
        }
    }
}

pub(crate) fn is_unreadable(error: &(dyn Error + 'static)) -> bool {
    iter::successors(Some(error), |&error| error.source()).any(|error| {
        matches!(
            error.downcast_ref::<SourceError>(),
            Some(
                SourceError::Io(_)
                    | SourceError::Host { .. }
                    | SourceError::Transfer { .. }
                    | SourceError::BodyChanged
            )
        )
    })
}

impl ReleaseFilesError {
    pub(crate) fn store_write(name: &str, source: impl Into<io::Error>) -> Self {
        Self::StoreWrite {
            name: name.to_owned(),
            source: source.into(),
        }
    }

    pub(crate) fn archive_unreadable(source: impl Into<io::Error>) -> Self {
        Self::from(ArchiveError::Read(source.into()))
    }

    pub(crate) fn next_step(&self) -> Cow<'static, str> {
        self.next().text()
    }

    pub(crate) fn read_fault(&self) -> ReadFault {
        match self {
            Self::OnCpu(failure) => failure.read_fault,
            Self::ImageArchive(source) => archive_fault(source),
            Self::StockPackage { source, .. } | Self::StockImageFile(source) => {
                content_fault(&**source)
            }
            Self::Build { source, .. } => build_fault(source),
            Self::Stored(_) => ReadFault::Unreadable,
            Self::FileDiffers(_) | Self::ImageDiffers { .. } | Self::HeldBytesDiffer(_) => {
                ReadFault::BytesDiffer
            }
            Self::RecordNotDropped { failure, .. } => failure.read_fault(),
            Self::Page(_)
            | Self::ReleasesFetch { .. }
            | Self::ReleasesUnreadable { .. }
            | Self::ReleaseMissing
            | Self::AssetMissing { .. }
            | Self::Release { .. }
            | Self::Fetch { .. }
            | Self::PickedRead { .. }
            | Self::RangeEndedEarly(_)
            | Self::StoreWrite { .. }
            | Self::FileNotInStore { .. } => ReadFault::Other,
        }
    }

    fn next(&self) -> NextStep {
        match self {
            Self::OnCpu(failure) => failure.next_step.clone(),
            Self::Page(failure) if failure.is_storage_full() => NextStep::FreeStorage,
            Self::StoreWrite { source, .. } if source.kind() == io::ErrorKind::QuotaExceeded => {
                NextStep::FreeStorage
            }
            Self::Page(_)
            | Self::Stored(_)
            | Self::StoreWrite { .. }
            | Self::ReleasesFetch { .. }
            | Self::RangeEndedEarly(_)
            | Self::HeldBytesDiffer(_)
            | Self::RecordNotDropped { .. } => NextStep::Reload,
            Self::ReleaseMissing => NextStep::ChooseReleaseAgain,
            Self::StockPackage { reading, .. } => reading.next_step(self.read_fault()),
            Self::PickedRead { source, .. } if PickReadFault::of_fixable(source).is_some() => {
                NextStep::ChooseSameFile
            }
            Self::ImageArchive(_) | Self::StockImageFile(_)
                if self.read_fault() == ReadFault::Unreadable =>
            {
                NextStep::Reload
            }
            Self::PickedRead { .. } | Self::Build { .. } | Self::FileNotInStore { .. } => {
                NextStep::ReportDefect
            }
            Self::Fetch { .. }
            | Self::ImageArchive(_)
            | Self::StockImageFile(_)
            | Self::FileDiffers(_)
            | Self::ReleasesUnreadable { .. }
            | Self::AssetMissing { .. }
            | Self::Release { .. }
            | Self::ImageDiffers { .. } => NextStep::ReportText,
        }
    }
}

impl fmt::Display for ReleaseFilesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Page(failure) => write!(f, "The browser failed: {failure}"),
            Self::ReleasesFetch { failure } => {
                write!(f, "The list of releases cannot be fetched: {failure}")
            }
            Self::ReleasesUnreadable { source } => {
                write!(f, "The server sent no list of releases: {source}")
            }
            Self::ReleaseMissing => {
                f.write_str("The list of releases no longer includes the chosen release")
            }
            Self::AssetMissing { release, name } => write!(
                f,
                "The release {release} on GitHub does not contain the file {name}"
            ),
            Self::Release { release, source } => write!(
                f,
                "{} of the release {release} cannot be read: {source}",
                ReleaseFile::Manifest.name()
            ),
            Self::Fetch {
                file: RemoteFile::Source { source, path },
                failure: TransferFailure::Status { status: 404, .. },
            } => write!(
                f,
                "{path} is missing at {} {}",
                source.repository, source.commit
            ),
            Self::Fetch { file, failure } => write!(f, "{file} cannot be fetched: {failure}"),
            Self::StockPackage { source, .. } => {
                write!(f, "The installer cannot read the stock package: {source}")
            }
            Self::PickedRead { name, source } => {
                write!(f, "The chosen file {name} cannot be read: {source}")
            }
            Self::ImageArchive(source) => write!(
                f,
                "The installer cannot read the image archive of the stock firmware: {source}"
            ),
            Self::RangeEndedEarly(ended) => write!(f, "{ended}"),
            Self::StockImageFile(source) => {
                write!(f, "The installer cannot read a stock file: {source}")
            }
            Self::FileDiffers(difference) => {
                let FileDifference {
                    file,
                    listed,
                    listed_size,
                    found,
                    found_size,
                } = &**difference;
                write!(
                    f,
                    "{file} differs from the release: the release lists {listed_size} bytes with \
                     SHA-256 {listed}. The file has {found_size} bytes with SHA-256 {found}"
                )
            }
            Self::Stored(unreadable) => write!(f, "{unreadable}"),
            Self::StoreWrite { name, source } => {
                write!(f, "The stored file {name} cannot be written: {source}")
            }
            Self::Build { partition, source } => {
                write!(f, "The image of {partition} cannot be built: {source}")
            }
            Self::ImageDiffers {
                partition,
                listed,
                found,
            } => write!(
                f,
                "The built image of {partition} differs from the release: the release lists \
                 SHA-256 {listed}, and the image has SHA-256 {found}"
            ),
            Self::FileNotInStore { partition, sha256 } => write!(
                f,
                "The image of {partition} is built from the file with SHA-256 {sha256}, which \
                 the stored files of the image lack"
            ),
            Self::OnCpu(failure) => f.write_str(&failure.cause),
            Self::HeldBytesDiffer(failure) => write!(
                f,
                "{} The installer dropped the pieces that it stored on an earlier try",
                cause_sentence(failure)
            ),
            Self::RecordNotDropped {
                failure,
                record,
                removal,
            } => write!(
                f,
                "{} The stored file {record} that lists the stored pieces cannot be removed: \
                 {removal}",
                cause_sentence(failure)
            ),
        }
    }
}

/// What a failure to read a stock package or a stock file tells of the bytes: a failure that
/// came from a read finds them unreadable, any other one finds them differing.
fn content_fault(error: &(dyn Error + 'static)) -> ReadFault {
    if is_unreadable(error) {
        ReadFault::Unreadable
    } else {
        ReadFault::BytesDiffer
    }
}

fn archive_fault(error: &ArchiveError) -> ReadFault {
    match error {
        ArchiveError::Read(_)
        | ArchiveError::Open(sevenz_rust2::Error::Io(..) | sevenz_rust2::Error::FileOpen(..)) => {
            ReadFault::Unreadable
        }
        ArchiveError::Write(_) => ReadFault::Other,
        ArchiveError::Open(_)
        | ArchiveError::CoderUndecodable { .. }
        | ArchiveError::ImageMissing { .. }
        | ArchiveError::Data(_)
        | ArchiveError::ChunkHeader { .. }
        | ArchiveError::ImageDiffers { .. }
        | ArchiveError::NoDecoderStart { .. } => ReadFault::BytesDiffer,
    }
}

fn build_fault(error: &ImageBuildError) -> ReadFault {
    match error {
        ImageBuildError::StockFixup { .. }
        | ImageBuildError::DexImport { .. }
        | ImageBuildError::AppImport { .. }
        | ImageBuildError::SignatureCut { .. }
        | ImageBuildError::Edit { .. }
        | ImageBuildError::SparseHeaders(_)
        | ImageBuildError::SizeDiffers { .. }
        | ImageBuildError::Recompressed { .. }
        | ImageBuildError::PlaceTaken { .. }
        | ImageBuildError::RunNotAtQueueHead { .. } => content_fault(error),
        ImageBuildError::OpenImage(_)
        | ImageBuildError::StoredFile { .. }
        | ImageBuildError::Content { .. }
        | ImageBuildError::ReadFreeBytes(_) => ReadFault::Unreadable,
        ImageBuildError::NotRegularFile { .. }
        | ImageBuildError::Compress { .. }
        | ImageBuildError::Output(_) => ReadFault::Other,
    }
}

impl Error for ReleaseFilesError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Page(source) => Some(source),
            Self::Release { source, .. } => Some(source),
            Self::ReleasesUnreadable { source } => Some(source),
            Self::Stored(unreadable) => unreadable.source(),
            Self::PickedRead { source, .. } => Some(source),
            Self::StoreWrite { source, .. } => Some(source),
            Self::StockPackage { source, .. } | Self::StockImageFile(source) => Some(source),
            Self::ImageArchive(source) => Some(source),
            Self::Build { source, .. } => Some(source),
            Self::HeldBytesDiffer(failure) => Some(&**failure),
            Self::RecordNotDropped { removal, .. } => Some(removal),
            Self::Fetch { .. }
            | Self::RangeEndedEarly(_)
            | Self::ReleasesFetch { .. }
            | Self::ReleaseMissing
            | Self::AssetMissing { .. }
            | Self::FileDiffers(_)
            | Self::ImageDiffers { .. }
            | Self::FileNotInStore { .. }
            | Self::OnCpu(_) => None,
        }
    }
}

impl From<HostFailure> for ReleaseFilesError {
    fn from(failure: HostFailure) -> Self {
        Self::Page(failure)
    }
}

impl From<ArchiveError> for ReleaseFilesError {
    fn from(error: ArchiveError) -> Self {
        Self::ImageArchive(Box::new(error))
    }
}

impl From<StoredFileUnreadable> for ReleaseFilesError {
    fn from(unreadable: StoredFileUnreadable) -> Self {
        Self::Stored(unreadable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_resize_of_a_stored_file_names_the_file_and_asks_for_free_space() {
        let error = ReleaseFilesError::store_write(
            "system.img",
            HostFailure::storage_full(
                "Failed to execute 'truncate' on 'FileSystemSyncAccessHandle': No space \
                 available for this operation.",
            ),
        );

        assert_eq!(
            error.to_string(),
            "The stored file system.img cannot be written: QuotaExceededError: Failed to \
             execute 'truncate' on 'FileSystemSyncAccessHandle': No space available for this \
             operation."
        );
        assert_eq!(error.next_step(), FREE_STORAGE);
    }

    #[test]
    fn a_stored_file_that_cannot_be_opened_names_the_file_and_asks_for_a_reload() {
        let error = ReleaseFilesError::from(StoredFileUnreadable {
            name: "boot.img".to_owned(),
            source: SourceError::Host {
                name: "NotFoundError".to_owned(),
                message: "A requested file or directory could not be found.".to_owned(),
            },
        });

        assert_eq!(
            error.to_string(),
            "The stored file boot.img cannot be read: the host failed the read: NotFoundError: \
             A requested file or directory could not be found."
        );
        assert_eq!(error.next_step(), RELOAD);
    }

    #[test]
    fn a_chosen_file_that_breaks_the_read_contract_is_a_defect_and_not_a_file_to_choose_again() {
        let picked_read = |source| ReleaseFilesError::PickedRead {
            name: "vendor.img.zst".to_owned(),
            source,
        };
        let broken = picked_read(SourceError::from(HostFailure::contract_violation(
            "read must return a Uint8Array",
        )));
        let unreadable = picked_read(SourceError::Host {
            name: "NotReadableError".to_owned(),
            message: "The file could not be read.".to_owned(),
        });

        assert_eq!(broken.next_step(), REPORT_DEFECT);
        assert_eq!(unreadable.next_step(), NextStep::ChooseSameFile.text());
    }

    #[test]
    fn an_image_built_from_differing_bytes_finds_them_also_once_it_crossed_from_a_cpu_job() {
        let differs = ReleaseFilesError::ImageDiffers {
            partition: "vendor".parse().unwrap(),
            listed: Sha256Digest::of(b"listed"),
            found: Sha256Digest::of(b"found"),
        };

        assert_eq!(differs.read_fault(), ReadFault::BytesDiffer);
        assert_eq!(
            ReleaseFilesError::OnCpu(CpuFailure::of(&differs)).read_fault(),
            ReadFault::BytesDiffer
        );
    }

    #[test]
    fn a_lost_connection_or_a_full_storage_finds_no_differing_bytes() {
        let lost = ReleaseFilesError::Fetch {
            file: RemoteFile::Stock("https://stock.example/firmware.7z".parse().unwrap()),
            failure: TransferFailure::Connection,
        };
        let full = ReleaseFilesError::store_write(
            "stock-0-part-0.7z",
            HostFailure::storage_full("No space available for this operation."),
        );

        assert_eq!(lost.read_fault(), ReadFault::Other);
        assert_eq!(full.read_fault(), ReadFault::Other);
        assert_eq!(
            ReleaseFilesError::OnCpu(CpuFailure::of(&full)).read_fault(),
            ReadFault::Other
        );
    }

    #[test]
    fn an_image_build_that_cannot_write_or_read_its_bytes_finds_no_differing_bytes() {
        let build = |source| ReleaseFilesError::Build {
            partition: "vendor".parse().unwrap(),
            source,
        };
        let full = build(ImageBuildError::Output(
            HostFailure::storage_full("No space available for this operation.").into(),
        ));
        let unreadable = build(ImageBuildError::ReadFreeBytes(SourceError::BodyChanged));

        assert_eq!(
            ReleaseFilesError::OnCpu(CpuFailure::of(&full)).read_fault(),
            ReadFault::Other
        );
        assert_eq!(
            ReleaseFilesError::OnCpu(CpuFailure::of(&unreadable)).read_fault(),
            ReadFault::Unreadable
        );
    }

    #[test]
    fn an_archive_whose_parts_cannot_be_read_finds_no_differing_bytes() {
        let open = ReleaseFilesError::from(ArchiveError::Open(sevenz_rust2::Error::Io(
            io::Error::other("the stored part cannot be read"),
            "".into(),
        )));
        let damaged = ReleaseFilesError::from(ArchiveError::ChunkHeader { offset: 32 });

        assert_eq!(open.read_fault(), ReadFault::Unreadable);
        assert_eq!(damaged.read_fault(), ReadFault::BytesDiffer);
    }
}
