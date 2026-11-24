// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::{fmt, io};

use byte_io::SourceError;
use ota_package::PackageError;
use release::PartitionName;
use sha256::Sha256Digest;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::host::HostFailure;
use crate::page_failure::{PageFailure, REPORT_DEFECT, page_failure};
use crate::release_files_failure::ReleaseFilesError;

const CHOOSE_OTHER_PLACE: &str =
    "Choose a place with free space for the zip, then download it again.";

#[wasm_bindgen(js_name = saveDialogFailure)]
#[must_use]
pub fn save_dialog_failure() -> JsValue {
    PackageFailure::SaveDialogFailed.to_page_failure()
}

#[derive(Debug)]
pub(crate) enum PackageFailure {
    Page(HostFailure),
    Compression(HostFailure),
    SaveDialogFailed,
    Files(ReleaseFilesError),
    Write(PackageError),
    ImagesUnreadable(SourceError),
    StoredImageSizeDiffers {
        partition: PartitionName,
        listed: u64,
        found: u64,
    },
    FileWrite(io::Error),
    FileClose(HostFailure),
    Differs {
        listed: Sha256Digest,
        listed_size: u64,
        found: Sha256Digest,
        found_size: u64,
    },
    FilesKept(HostFailure),
}

impl PackageFailure {
    pub(crate) fn of_file_write(stored_name: Option<&str>, source: io::Error) -> Self {
        match stored_name {
            Some(name) => Self::Files(ReleaseFilesError::store_write(name, source)),
            None => Self::FileWrite(source),
        }
    }

    pub(crate) fn of_file_close(stored_name: Option<&str>, failure: HostFailure) -> Self {
        match stored_name {
            Some(name) => Self::Files(ReleaseFilesError::store_write(name, failure)),
            None => Self::FileClose(failure),
        }
    }

    pub(crate) fn to_page_failure(&self) -> JsValue {
        page_failure(self, self.next_step())
    }

    pub(crate) fn to_note(&self) -> PageFailure {
        PageFailure::new(self, self.next_step())
    }

    fn next_step(&self) -> &'static str {
        match self {
            Self::Files(failure) => failure.next_step(),
            Self::SaveDialogFailed => "Download the zip again.",
            Self::Page(_) | Self::Write(_) => REPORT_DEFECT,
            Self::ImagesUnreadable(_) | Self::Compression(_) => {
                "Reload the page, then download the zip again. If this happens again, report this \
                 text to us."
            }
            Self::StoredImageSizeDiffers { .. } => {
                "Download the zip again. The page checks the size of each stored image first, \
                 then completes or replaces each image of the wrong size."
            }
            Self::FileWrite(_) | Self::FileClose(_) => CHOOSE_OTHER_PLACE,
            Self::Differs { .. } => "Report this text to us.",
            Self::FilesKept(_) => {
                "The next run deletes them. To delete them now, clear the data of this site in \
                 the settings of the browser."
            }
        }
    }
}

impl fmt::Display for PackageFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Page(failure) => write!(f, "The browser failed: {failure}"),
            Self::Compression(failure) => {
                write!(
                    f,
                    "The browser could not compress a part of the zip: {failure}"
                )
            }
            Self::Files(failure) => failure.fmt(f),
            Self::SaveDialogFailed => f.write_str("The save dialog of the browser did not open"),
            Self::Write(source) => write!(f, "The zip cannot be written: {source}"),
            Self::ImagesUnreadable(source) => {
                write!(f, "The stored images cannot be read for the zip: {source}")
            }
            Self::StoredImageSizeDiffers {
                partition,
                listed,
                found,
            } => write!(
                f,
                "The stored image of {partition} has {found} bytes, and the release lists \
                 {listed} bytes for it"
            ),
            Self::FileWrite(source) => {
                write!(
                    f,
                    "The zip cannot be written into the chosen file: {source}"
                )
            }
            Self::FileClose(failure) => write!(
                f,
                "The browser did not save the zip into the chosen file: {failure}"
            ),
            Self::Differs {
                listed,
                listed_size,
                found,
                found_size,
            } => write!(
                f,
                "The zip differs from the release: the release lists {listed_size} bytes with \
                 SHA-256 {listed}, and the zip has {found_size} bytes with SHA-256 {found}. The \
                 chosen file is unchanged."
            ),
            Self::FilesKept(failure) => write!(
                f,
                "The zip is saved, but the browser did not delete the images that it stored for \
                 the zip: {failure}"
            ),
        }
    }
}

impl Error for PackageFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Write(source) => Some(source),
            Self::ImagesUnreadable(source) => Some(source),
            Self::FileWrite(source) => Some(source),
            Self::Page(source)
            | Self::Compression(source)
            | Self::FileClose(source)
            | Self::FilesKept(source) => Some(source),
            Self::Files(source) => Some(source),
            Self::SaveDialogFailed | Self::StoredImageSizeDiffers { .. } | Self::Differs { .. } => {
                None
            }
        }
    }
}

impl From<ReleaseFilesError> for PackageFailure {
    fn from(failure: ReleaseFilesError) -> Self {
        Self::Files(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release_files_failure::FREE_STORAGE;

    fn quota_exceeded() -> io::Error {
        HostFailure::storage_full("No space available for this operation.").into()
    }

    #[test]
    fn a_zip_in_page_storage_that_cannot_be_written_names_the_file_and_asks_for_free_space() {
        let error = PackageFailure::of_file_write(Some("pong.zip"), quota_exceeded());

        assert_eq!(
            error.to_string(),
            "The stored file pong.zip cannot be written: QuotaExceededError: No space available \
             for this operation."
        );
        assert_eq!(error.next_step(), FREE_STORAGE);
    }

    #[test]
    fn a_chosen_zip_file_that_cannot_be_written_asks_for_another_place() {
        let error = PackageFailure::of_file_write(None, quota_exceeded());

        assert_eq!(
            error.to_string(),
            "The zip cannot be written into the chosen file: QuotaExceededError: No space \
             available for this operation."
        );
        assert_eq!(error.next_step(), CHOOSE_OTHER_PLACE);
    }

    #[test]
    fn a_stored_image_of_the_wrong_size_names_both_sizes_and_asks_for_the_zip_again() {
        let error = PackageFailure::StoredImageSizeDiffers {
            partition: "system".parse().expect("system is a partition name"),
            listed: 8192,
            found: 4096,
        };

        assert_eq!(
            error.to_string(),
            "The stored image of system has 4096 bytes, and the release lists 8192 bytes for it"
        );
        assert_eq!(
            error.next_step(),
            "Download the zip again. The page checks the size of each stored image first, then \
             completes or replaces each image of the wrong size."
        );
    }
}
