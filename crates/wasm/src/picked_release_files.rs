// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::io::Write;
use std::rc::Rc;

use byte_io::{ByteSource, CopyError, READ_PIECE_LEN, Scratch, SourceBody, to_len, visit_pieces};

use crate::arrived_bytes::FileArrival;
use crate::file_fetches::Fetch;
use crate::host_sink::HostSink;
use crate::page::Storage;
use crate::picked_files::{AskedFile, AskedFiles, FilePicker, PickedFileCheck};
use crate::release_files_failure::ReleaseFilesError;
use crate::remote_file::RemoteFile;
use crate::stored_files::Destination;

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

pub(crate) async fn pick_release_files_the_page_cannot_download<'f, 'a: 'f>(
    storage: &Storage,
    file_picker: &FilePicker<'_>,
    fetches: impl IntoIterator<Item = &'f Fetch<'a>>,
) -> Result<PickedReleaseFiles, ReleaseFilesError> {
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
                size: fetch.to.size,
            };
            Some((address.as_str(), asked))
        })
        .collect();
    let Some(&probed) = assets.keys().next() else {
        return Ok(PickedReleaseFiles::default());
    };
    if storage.can_download(probed).await? {
        return Ok(PickedReleaseFiles::default());
    }
    let asked: Vec<AskedFile<'_>> = assets.into_values().collect();
    let picked = file_picker
        .pick_files(AskedFiles::ReleaseFiles, &asked, PickedFileCheck::Content)
        .await?;
    Ok(PickedReleaseFiles(
        asked
            .into_iter()
            .zip(picked)
            .map(|(file, picked)| {
                let picked = PickedReleaseFile {
                    name: file.file_name.to_owned(),
                    source: picked.bytes,
                };
                (file.address.to_owned(), picked)
            })
            .collect(),
    ))
}

impl PickedReleaseFile {
    pub(crate) fn copy_to(
        &self,
        storage: &Storage,
        to: &Destination<'_>,
        arrival: &FileArrival,
    ) -> Result<(), ReleaseFilesError> {
        let stored = to.name.to_string();
        let mut sink = HostSink::open(storage.file_from(&stored, to.offset)?)?;
        let _copied: u64 = visit_pieces(
            &SourceBody::new(Rc::clone(&self.source)),
            &mut Scratch::new(READ_PIECE_LEN),
            |piece| {
                sink.write_all(piece).map_err(CopyError::Sink)?;
                arrival.add(to_len(piece.len()));
                Ok(())
            },
        )
        .map_err(|error| match error {
            CopyError::Source(source) => ReleaseFilesError::PickedRead {
                name: self.name.clone(),
                source,
            },
            CopyError::Sink(source) => ReleaseFilesError::store_write(&stored, source),
        })?;
        sink.flush()
            .map_err(|source| ReleaseFilesError::store_write(&stored, source))
    }
}
