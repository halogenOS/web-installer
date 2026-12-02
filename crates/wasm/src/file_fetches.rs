// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use byte_io::{SourceBody, to_len};
use futures_util::TryStreamExt;
use futures_util::stream::FuturesUnordered;
use release::lfs_pointer;
use sha256::Sha256Digest;

use crate::arrived_bytes::{ArrivedBytes, FileArrival};
use crate::file_digest::FileDigest;
use crate::file_store_records::CheckedFile;
use crate::kept_images::{KeptImages, StoredStart, prepare_stored_image};
use crate::kept_stores::StoreRecord;
use crate::page::{Download, DownloadTarget, Storage, Transfer};
use crate::picked_release_files::PickedReleaseFiles;
use crate::release_files_failure::{FileDifference, ReleaseFilesError};
use crate::remote_file::RemoteFile;
use crate::stored_files::{Destination, StoredFileUnreadable};

pub(crate) struct Fetch<'a> {
    pub(crate) file: RemoteFile,
    pub(crate) to: Destination<'a>,
    placement: Placement,
}

/// Where a fetch writes into the stored file.
enum Placement {
    /// At the offset of a store that other fetches fill too, whose record lists the file once
    /// checked.
    InStore(Rc<StoreRecord<CheckedFile>>),
    /// Into the whole stored image, after its stored start, if any.
    WholeImage(Option<StoredStart>),
}

impl<'a> Fetch<'a> {
    pub(crate) fn in_store(
        file: RemoteFile,
        to: Destination<'a>,
        record: Rc<StoreRecord<CheckedFile>>,
    ) -> Self {
        Self {
            file,
            to,
            placement: Placement::InStore(record),
        }
    }

    pub(crate) fn whole_image(file: RemoteFile, to: Destination<'a>, kept: &KeptImages) -> Self {
        let start = kept.stored_start(to.name, &file);
        Self {
            file,
            to,
            placement: Placement::WholeImage(start),
        }
    }

    pub(crate) fn stored_start(&self) -> Option<&StoredStart> {
        match &self.placement {
            Placement::InStore(_) => None,
            Placement::WholeImage(start) => start.as_ref(),
        }
    }

    pub(crate) fn record_checked(&self) -> Result<(), ReleaseFilesError> {
        match &self.placement {
            Placement::InStore(record) => record.append(&CheckedFile::of(&self.to)),
            Placement::WholeImage(_) => Ok(()),
        }
    }
}

/// Stores and checks every fetch, and calls `on_stored` with each as soon as its file is stored and
/// checked, whatever the order in which the fetches end.
pub(crate) async fn fetch_all<'f, 'a>(
    storage: &Storage,
    fetches: &'f [Fetch<'a>],
    picked: &PickedReleaseFiles,
    arrived: &ArrivedBytes,
    mut on_stored: impl FnMut(&'f Fetch<'a>),
) -> Result<(), ReleaseFilesError> {
    let mut begun_fetches = FuturesUnordered::new();
    for fetch in fetches {
        let arrival = arrived.file(fetch.to.size);
        if let Some(file) = picked.file(&fetch.file) {
            file.copy_to(storage, &fetch.to, &arrival)?;
            fetch.record_checked()?;
            on_stored(fetch);
        } else {
            let begun = begin_fetch(storage, fetch, arrival.clone())?;
            begun_fetches.push(async move {
                finish_fetch(storage, fetch, begun, arrival).await?;
                fetch.record_checked()?;
                Ok::<_, ReleaseFilesError>(fetch)
            });
        }
    }
    while let Some(fetch) = begun_fetches.try_next().await? {
        on_stored(fetch);
    }
    Ok(())
}

/// A download of `file` into the destination of a fetch.
struct BegunFetch {
    file: RemoteFile,
    digest: FileDigest,
    download: Download,
}

impl BegunFetch {
    fn start(
        storage: &Storage,
        file: RemoteFile,
        to: &Destination<'_>,
        digest: FileDigest,
    ) -> Result<Self, ReleaseFilesError> {
        let target = DownloadTarget {
            name: &to.name.to_string(),
            offset: to.offset,
            size: to.size,
        };
        let download = storage.start_download(&file.address(), &target, &digest)?;
        Ok(Self {
            file,
            digest,
            download,
        })
    }

    /// The size and the SHA-256 of the file received by the download.
    async fn received(self) -> Result<(u64, Sha256Digest), ReleaseFilesError> {
        match self.download.end().await? {
            Transfer::Received { value } => Ok((value, self.digest.digest())),
            Transfer::Failed { failure } => Err(ReleaseFilesError::Fetch {
                file: self.file,
                failure,
            }),
        }
    }
}

/// Starts `fetch` after the start of the image stored by an earlier run, if there is one.
fn begin_fetch(
    storage: &Storage,
    fetch: &Fetch<'_>,
    arrival: FileArrival,
) -> Result<BegunFetch, ReleaseFilesError> {
    let Some(start) = fetch.stored_start() else {
        return BegunFetch::start(
            storage,
            fetch.file.clone(),
            &fetch.to,
            FileDigest::new(arrival),
        );
    };
    // fetch_whole_images sized the stored image to its stored start.
    let name = fetch.to.name.to_string();
    let stored = SourceBody::new(Rc::new(storage.open_stored(&name)?));
    let digest = FileDigest::of_stored_start(arrival, &stored)
        .map_err(|source| StoredFileUnreadable { name, source })?;
    BegunFetch::start(storage, start.file.clone(), &fetch.to, digest)
}

/// Awaits `begun` and checks the file received by the download against the listing of `fetch`.
/// The fetch starts again from byte 0 when the host cannot continue the stored bytes, or when the
/// file received is a Git LFS pointer instead of the listed file.
async fn finish_fetch(
    storage: &Storage,
    fetch: &Fetch<'_>,
    begun: BegunFetch,
    arrival: FileArrival,
) -> Result<(), ReleaseFilesError> {
    let begun = if fetch.stored_start().is_some() {
        match resume_outcome(begun.received().await, &fetch.to)? {
            ResumeOutcome::Complete => return Ok(()),
            ResumeOutcome::FetchFromStart => {
                restart_fetch(storage, fetch, fetch.file.clone(), arrival.clone()).await?
            }
        }
    } else {
        begun
    };
    let mut file = begun.file.clone();
    let mut found = begun.received().await?;
    if let Some(object) = file.lfs_object()
        && found == lfs_pointer_facts(&fetch.to)
    {
        found = restart_fetch(storage, fetch, object.clone(), arrival)
            .await?
            .received()
            .await?;
        file = object;
    }
    let (found_size, found) = found;
    if found_size != fetch.to.size || found != fetch.to.sha256 {
        return Err(ReleaseFilesError::FileDiffers(Box::new(FileDifference {
            file,
            listed: fetch.to.sha256,
            listed_size: fetch.to.size,
            found,
            found_size,
        })));
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum ResumeOutcome {
    Complete,
    FetchFromStart,
}

/// Returns the outcome of a fetch that continued stored bytes. The host cannot continue the stored
/// bytes when the failure is a range refusal or when the bytes do not make up the listed file, so
/// the fetch starts again from byte 0. Every other failure is returned unchanged.
fn resume_outcome(
    found: Result<(u64, Sha256Digest), ReleaseFilesError>,
    to: &Destination<'_>,
) -> Result<ResumeOutcome, ReleaseFilesError> {
    match found {
        Ok(found) if found == (to.size, to.sha256) => Ok(ResumeOutcome::Complete),
        Ok(_) => Ok(ResumeOutcome::FetchFromStart),
        Err(ReleaseFilesError::Fetch { failure, .. }) if failure.refuses_range() => {
            Ok(ResumeOutcome::FetchFromStart)
        }
        Err(error) => Err(error),
    }
}

/// Starts `fetch` again from byte 0 of `file`. A whole image first drops its stored bytes, so that
/// its length again counts the bytes sent by `file` from the start.
async fn restart_fetch(
    storage: &Storage,
    fetch: &Fetch<'_>,
    file: RemoteFile,
    arrival: FileArrival,
) -> Result<BegunFetch, ReleaseFilesError> {
    if let Placement::WholeImage(_) = fetch.placement {
        prepare_stored_image(storage, &fetch.to, 0, &file).await?;
    }
    BegunFetch::start(storage, file, &fetch.to, FileDigest::new(arrival))
}

fn lfs_pointer_facts(to: &Destination<'_>) -> (u64, Sha256Digest) {
    let pointer = lfs_pointer(to.sha256, to.size);
    (to_len(pointer.len()), Sha256Digest::of(pointer.as_bytes()))
}

#[cfg(test)]
mod tests {
    use std::io;

    use byte_io::SourceError;

    use super::*;
    use crate::host::HostFailure;
    use crate::retry::TransferFailure;
    use crate::stored_files::StoredName;

    const IMAGE: &[u8] = b"super image";

    fn listed() -> Destination<'static> {
        Destination {
            name: StoredName::SuperEmpty,
            offset: 0,
            size: to_len(IMAGE.len()),
            sha256: Sha256Digest::of(IMAGE),
        }
    }

    fn failed_fetch(status: u16) -> ReleaseFilesError {
        ReleaseFilesError::Fetch {
            file: RemoteFile::Asset {
                release: "1".to_owned(),
                name: "super_empty.img".to_owned(),
                address: "https://release.example/super_empty.img".to_owned(),
            },
            failure: TransferFailure::Status {
                status,
                retry_after: None,
            },
        }
    }

    #[test]
    fn a_resume_that_ends_in_the_listed_file_completes_the_fetch() {
        let found = Ok((listed().size, listed().sha256));
        assert_eq!(
            resume_outcome(found, &listed()).ok(),
            Some(ResumeOutcome::Complete)
        );
    }

    #[test]
    fn a_resume_that_ends_in_other_bytes_fetches_from_byte_0() {
        let found = Ok((listed().size, Sha256Digest::of(b"other image")));
        assert_eq!(
            resume_outcome(found, &listed()).ok(),
            Some(ResumeOutcome::FetchFromStart)
        );
    }

    #[test]
    fn a_resume_whose_range_the_host_refuses_fetches_from_byte_0() {
        assert_eq!(
            resume_outcome(Err(failed_fetch(416)), &listed()).ok(),
            Some(ResumeOutcome::FetchFromStart)
        );
    }

    #[test]
    fn a_resume_that_fails_in_any_other_way_returns_its_failure() {
        let failures = [
            failed_fetch(404),
            ReleaseFilesError::Page(HostFailure::contract_violation(
                "download must give a result",
            )),
            ReleaseFilesError::Stored(StoredFileUnreadable {
                name: "super_empty.img".to_owned(),
                source: SourceError::Io(io::Error::other("the stored file cannot be read")),
            }),
        ];
        for failure in failures {
            let shown = failure.to_string();
            assert!(resume_outcome(Err(failure), &listed()).is_err(), "{shown}");
        }
    }
}
