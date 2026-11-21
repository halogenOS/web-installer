// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::io::Write;
use std::iter;
use std::rc::Rc;

use byte_io::{ByteSource, READ_PIECE_LEN, Scratch, SourceBody};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;

use crate::host_sink::HostSink;
use crate::page::{KeptFile, Storage};
use crate::release_files_failure::ReleaseFilesError;
use crate::remote_file::RemoteFile;
use crate::stored_files::{Destination, StoredFileUnreadable, StoredName, create_stored_file};

/// The images that an earlier run stored and this run asks for again.
pub(crate) struct KeptImages(BTreeMap<String, KeptImage>);

enum KeptImage {
    /// The stored image has the size and the SHA-256 that the release lists for it.
    Complete,
    /// The stored image contains the first `len` bytes of the listed image, as `address` served
    /// them.
    Started { len: u64, address: String },
}

/// The first bytes of an image that an earlier run stored, and the file that serves the rest.
pub(crate) struct StoredStart {
    pub(crate) len: u64,
    pub(crate) file: RemoteFile,
}

impl KeptImages {
    /// Whether the stored image has the size and the SHA-256 that the release lists for it.
    pub(crate) fn has(&self, name: StoredName<'_>) -> bool {
        matches!(self.0.get(&name.to_string()), Some(KeptImage::Complete))
    }

    /// The first bytes of the image `name` that an earlier run stored from `listed` or from the
    /// Git LFS object of `listed`. Only a digest computed over the whole image checks them.
    pub(crate) fn stored_start(
        &self,
        name: StoredName<'_>,
        listed: &RemoteFile,
    ) -> Option<StoredStart> {
        let Some(KeptImage::Started { len, address }) = self.0.get(&name.to_string()) else {
            return None;
        };
        iter::once(listed.clone())
            .chain(listed.lfs_object())
            .find(|file| file.address() == *address)
            .map(|file| StoredStart { len: *len, file })
    }
}

/// The listed image whose first bytes a stored image contains, and the address that served them.
#[derive(Serialize, Deserialize)]
struct ImageStartRecord {
    sha256: Sha256Digest,
    address: String,
}

/// Removes every stored file of an earlier run except the images this run asks for and their start
/// records, and checks the bytes of each kept image, since a run may store bytes before it finds
/// that they differ.
pub(crate) async fn keep_stored_images(
    storage: &Storage,
    images: &[Destination<'_>],
) -> Result<KeptImages, ReleaseFilesError> {
    let names = images
        .iter()
        .flat_map(|image| {
            [
                image.name.to_string(),
                StoredName::StartRecord(&image.name).to_string(),
            ]
        })
        .collect();
    let kept = storage.keep_files(names).await?;
    let mut kept_images = BTreeMap::new();
    for image in images {
        let name = image.name.to_string();
        let Some(file) = kept.iter().find(|file| file.name == name) else {
            continue;
        };
        let state = match stored_image_use(file.size, image.size) {
            StoredImageUse::Continue(len) => recorded_address(storage, &kept, image)?
                .map(|address| KeptImage::Started { len, address }),
            StoredImageUse::CheckDigest => {
                (stored_digest(storage, &name)? == image.sha256).then_some(KeptImage::Complete)
            }
            StoredImageUse::FetchAgain => None,
        };
        kept_images.extend(state.map(|state| (name, state)));
    }
    Ok(KeptImages(kept_images))
}

#[derive(Debug, PartialEq, Eq)]
enum StoredImageUse {
    Continue(u64),
    CheckDigest,
    FetchAgain,
}

/// An image that the page fetches whole grows as its bytes arrive, so a stored image shorter than
/// listed contains its start.
fn stored_image_use(stored_len: u64, listed_len: u64) -> StoredImageUse {
    match stored_len.cmp(&listed_len) {
        Ordering::Less if stored_len > 0 => StoredImageUse::Continue(stored_len),
        Ordering::Equal => StoredImageUse::CheckDigest,
        Ordering::Less | Ordering::Greater => StoredImageUse::FetchAgain,
    }
}

/// The address that the start record of `image` names, when the record belongs to the listed
/// image. A record of another image, or one that this version cannot read, names none.
fn recorded_address(
    storage: &Storage,
    kept: &[KeptFile],
    image: &Destination<'_>,
) -> Result<Option<String>, ReleaseFilesError> {
    let name = StoredName::StartRecord(&image.name).to_string();
    if !kept.iter().any(|file| file.name == name) {
        return Ok(None);
    }
    let record = storage.open_stored(&name)?;
    let bytes = record
        .read_up_to(0, record.len())
        .map_err(|source| StoredFileUnreadable { name, source })?;
    Ok(serde_json::from_slice::<ImageStartRecord>(&bytes)
        .ok()
        .filter(|record| record.sha256 == image.sha256)
        .map(|record| record.address))
}

/// Gives the stored image of `to` the first `len` bytes that it keeps, and records `file` as the
/// address that serves its bytes, before any byte of `file` arrives.
pub(crate) async fn prepare_stored_image(
    storage: &Storage,
    to: &Destination<'_>,
    len: u64,
    file: &RemoteFile,
) -> Result<(), ReleaseFilesError> {
    create_stored_file(storage, &to.name.to_string(), len).await?;
    let name = StoredName::StartRecord(&to.name).to_string();
    let record = serde_json::to_vec(&ImageStartRecord {
        sha256: to.sha256,
        address: file.address(),
    })
    .expect("serde_json writes a digest and a text");
    create_stored_file(storage, &name, 0).await?;
    let mut sink = HostSink::open(storage.file_from(&name, 0)?)?;
    sink.write_all(&record)
        .and_then(|()| sink.flush())
        .map_err(|source| ReleaseFilesError::store_write(&name, source))
}

fn stored_digest(storage: &Storage, name: &str) -> Result<Sha256Digest, ReleaseFilesError> {
    Sha256Digest::of_body(
        &SourceBody::new(Rc::new(storage.open_stored(name)?)),
        &mut Scratch::new(READ_PIECE_LEN),
    )
    .map_err(|source| {
        ReleaseFilesError::Stored(StoredFileUnreadable {
            name: name.to_owned(),
            source,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED_LEN: u64 = 8;

    #[test]
    fn a_stored_image_shorter_than_listed_continues_after_its_stored_bytes() {
        assert_eq!(stored_image_use(3, LISTED_LEN), StoredImageUse::Continue(3));
    }

    #[test]
    fn a_stored_image_of_the_listed_size_is_kept_only_after_a_digest_check() {
        assert_eq!(
            stored_image_use(LISTED_LEN, LISTED_LEN),
            StoredImageUse::CheckDigest
        );
    }

    #[test]
    fn a_stored_image_longer_than_listed_is_fetched_again() {
        assert_eq!(
            stored_image_use(LISTED_LEN + 1, LISTED_LEN),
            StoredImageUse::FetchAgain
        );
    }

    #[test]
    fn an_empty_stored_image_is_fetched_again() {
        assert_eq!(stored_image_use(0, LISTED_LEN), StoredImageUse::FetchAgain);
    }
}
