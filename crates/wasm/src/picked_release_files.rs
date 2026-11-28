// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::rc::Rc;

use byte_io::{ByteSource, SourceBody, to_len};

use crate::arrived_bytes::FileArrival;
use crate::file_fetches::Fetch;
use crate::page::Storage;
use crate::picked_files::{AskedFile, Picked};
use crate::release_files_failure::ReleaseFilesError;
use crate::remote_file::RemoteFile;
use crate::shown_size::ShownSize;
use crate::stored_files::{Destination, copy_to_stored_file};

#[derive(Default)]
pub(crate) struct PickedReleaseFiles(BTreeMap<String, PickedReleaseFile>);

pub(crate) struct PickedReleaseFile {
    name: String,
    source: Rc<dyn ByteSource>,
}

impl PickedReleaseFiles {
    pub(crate) fn file(&self, file: &RemoteFile) -> Option<&PickedReleaseFile> {
        let RemoteFile::Asset { address, .. } = file else {
            return None;
        };
        self.0.get(address)
    }
}

pub(crate) async fn release_files_to_pick<'f, 'a: 'f>(
    storage: &Storage,
    fetches: impl IntoIterator<Item = &'f Fetch<'a>>,
) -> Result<Vec<AskedFile<'f>>, ReleaseFilesError> {
    let assets: BTreeMap<&str, AskedFile<'_>> = fetches
        .into_iter()
        .filter_map(|fetch| {
            let RemoteFile::Asset { name, address, .. } = &fetch.file else {
                return None;
            };
            let asked = AskedFile {
                file_name: name,
                address,
                sha256: fetch.to.sha256,
                size: ShownSize(fetch.to.size),
            };
            Some((address.as_str(), asked))
        })
        .collect();
    let Some(&probed) = assets.keys().next() else {
        return Ok(Vec::new());
    };
    if storage.can_download(probed).await? {
        return Ok(Vec::new());
    }
    Ok(assets.into_values().collect())
}

impl PickedReleaseFiles {
    pub(crate) fn of(asked: &[AskedFile<'_>], picked: BTreeMap<usize, Picked>) -> Self {
        Self(
            picked
                .into_iter()
                .map(|(index, picked)| {
                    let file = &asked[index];
                    let picked = PickedReleaseFile {
                        name: file.file_name.to_owned(),
                        source: picked.bytes,
                    };
                    (file.address.to_owned(), picked)
                })
                .collect(),
        )
    }
}

impl PickedReleaseFile {
    pub(crate) fn copy_to(
        &self,
        storage: &Storage,
        to: &Destination<'_>,
        arrival: &FileArrival,
    ) -> Result<(), ReleaseFilesError> {
        copy_to_stored_file(
            storage,
            &SourceBody::new(Rc::clone(&self.source)),
            to,
            |piece| arrival.add(to_len(piece.len())),
            |source| ReleaseFilesError::PickedRead {
                name: self.name.clone(),
                source,
            },
        )
    }
}
