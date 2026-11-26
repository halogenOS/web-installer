// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use byte_io::{ByteSource, READ_PIECE_LEN, Scratch, SourceBody, SourceError, to_len, visit_pieces};
use futures_util::lock::Mutex;
use release::StockPackage;
use serde::{Deserialize, Serialize};
use sha256::{RunningDigest, Sha256Digest};
use tsify::Tsify;
use wasm_bindgen::JsValue;

use crate::cpu_job::{CpuWork, JobFile, run_on_cpu};
use crate::cpu_page::CpuStorage;
use crate::host::HostFailure;
use crate::page::{PickedPageFile, Storage};
use crate::page_failure::InstallFailure;
use crate::progress::{AwaitedFile, Progress, ShownPercent};
use crate::release_files_failure::{ReleaseFilesError, wrong_digest_failure, wrong_length_failure};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Tsify)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AskedFiles {
    StockFirmware,
    ReleaseFiles,
}

#[derive(Debug, Serialize, Tsify)]
pub(crate) struct AskedFile<'a> {
    pub(crate) file_name: &'a str,
    pub(crate) address: &'a str,
    pub(crate) sha256: Sha256Digest,
    pub(crate) size: u64,
}

impl<'a> From<&'a StockPackage> for AskedFile<'a> {
    fn from(package: &'a StockPackage) -> Self {
        Self {
            file_name: package.file_name.as_str(),
            address: package.address.as_str(),
            sha256: package.sha256,
            size: package.size,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PickedFileCheck {
    Identity,
    Content,
}

impl PickedFileCheck {
    fn reads_digest(self, awaited: &[AskedFile<'_>], len: u64) -> bool {
        let same_length = awaited.iter().filter(|file| file.size == len).count();
        match self {
            Self::Identity => same_length > 1,
            Self::Content => same_length > 0,
        }
    }
}

pub(crate) struct Picked {
    pub(crate) name: String,
    pub(crate) file: JsValue,
    pub(crate) bytes: Rc<dyn ByteSource>,
}

impl Picked {
    pub(crate) fn job_file(&self) -> JobFile {
        JobFile::File {
            name: self.name.clone(),
            file: self.file.clone(),
        }
    }
}

pub(crate) struct FilePicker<'s> {
    storage: &'s Storage,
    turn: Mutex<()>,
}

impl<'s> FilePicker<'s> {
    pub(crate) fn new(storage: &'s Storage) -> Self {
        Self {
            storage,
            turn: Mutex::new(()),
        }
    }

    pub(crate) async fn pick_files(
        &self,
        asked: AskedFiles,
        awaited: &[AskedFile<'_>],
        check: PickedFileCheck,
    ) -> Result<Vec<Picked>, ReleaseFilesError> {
        let mut picked: Vec<Option<Picked>> = awaited.iter().map(|_| None).collect();
        self.pick_each_file(asked, awaited, check, |index, pick| {
            picked[index] = Some(pick);
        })
        .await?;
        Ok(picked.into_iter().flatten().collect())
    }

    pub(crate) async fn pick_each_file(
        &self,
        asked: AskedFiles,
        awaited: &[AskedFile<'_>],
        check: PickedFileCheck,
        mut on_picked: impl FnMut(usize, Picked),
    ) -> Result<(), ReleaseFilesError> {
        let storage = self.storage;
        let mut picked = vec![false; awaited.len()];
        let mut wrong_picks = Vec::new();
        while picked.contains(&false) {
            let files = awaited
                .iter()
                .zip(&picked)
                .map(|(file, &picked)| AwaitedFile { file, picked })
                .collect();
            let picks = self
                .picks_on_screen(asked, files, std::mem::take(&mut wrong_picks))
                .await?;
            let picks = picks
                .into_iter()
                .map(
                    |PickedPageFile { name, file }| match storage.read_file(&file) {
                        Ok(source) => Ok(Picked {
                            name,
                            file,
                            bytes: Rc::new(source),
                        }),
                        Err(source) => Err(ReleaseFilesError::PickedRead { name, source }),
                    },
                )
                .collect::<Result<Vec<_>, _>>()?;
            let digests = digests_to_check(storage, asked, awaited, &picks, check).await?;
            for (pick, digest) in picks.into_iter().zip(digests) {
                match recognize(awaited, &pick.name, pick.bytes.len(), digest) {
                    Ok(index) if !picked[index] => {
                        picked[index] = true;
                        on_picked(index, pick);
                    }
                    Ok(_picked_before) => {}
                    Err(refusal) => wrong_picks.push(refusal),
                }
            }
        }
        storage.report(&Progress::PickedFilesAccepted { asked });
        Ok(())
    }

    async fn picks_on_screen(
        &self,
        asked: AskedFiles,
        files: Vec<AwaitedFile<'_>>,
        wrong_picks: Vec<InstallFailure>,
    ) -> Result<Vec<PickedPageFile>, ReleaseFilesError> {
        let _turn = self.turn.lock().await;
        self.storage.report(&Progress::ChoosingFiles {
            asked,
            files,
            wrong_picks,
        });
        let picks = self.storage.picked_files().await?;
        self.storage.report(&Progress::FilesPicked { asked });
        Ok(picks)
    }
}

async fn digests_to_check(
    storage: &Storage,
    asked: AskedFiles,
    awaited: &[AskedFile<'_>],
    picks: &[Picked],
    check: PickedFileCheck,
) -> Result<Vec<Option<Sha256Digest>>, ReleaseFilesError> {
    let read = |pick: &Picked| check.reads_digest(awaited, pick.bytes.len());
    let files: Vec<JobFile> = picks
        .iter()
        .filter(|pick| read(pick))
        .map(Picked::job_file)
        .collect();
    let sent = files.len();
    let found = if files.is_empty() {
        Vec::new()
    } else {
        run_on_cpu(storage, PickedFilesRead { asked, files }).await?
    };
    if found.len() != sent {
        return Err(HostFailure::contract_violation(format!(
            "the digest check of {sent} picked files answered {} digests",
            found.len()
        ))
        .into());
    }
    let mut found = found.into_iter();
    Ok(picks
        .iter()
        .map(|pick| if read(pick) { found.next() } else { None })
        .collect())
}

fn recognize(
    awaited: &[AskedFile<'_>],
    name: &str,
    len: u64,
    digest: Option<Sha256Digest>,
) -> Result<usize, InstallFailure> {
    let has_len = |file: &AskedFile<'_>| file.size == len;
    match digest {
        None => awaited
            .iter()
            .position(has_len)
            .ok_or_else(|| wrong_length_failure(name, len)),
        Some(found) => awaited
            .iter()
            .position(|file| has_len(file) && file.sha256 == found)
            .ok_or_else(|| wrong_digest_failure(name, found)),
    }
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct PickedFilesRead {
    asked: AskedFiles,
    files: Vec<JobFile>,
}

impl CpuWork for PickedFilesRead {
    type Reply = Vec<Sha256Digest>;

    async fn run(self, page: &CpuStorage) -> Result<Vec<Sha256Digest>, ReleaseFilesError> {
        let unreadable = |file: &JobFile, source| ReleaseFilesError::PickedRead {
            name: file.name().to_owned(),
            source,
        };
        let sources = page.read_job_files(&self.files, unreadable).await?;
        let mut digests = PickedFileDigests {
            page,
            asked: self.asked,
            done: 0,
            total: sources.iter().map(|source| source.len()).sum(),
            shown: ShownPercent::default(),
        };
        self.files
            .iter()
            .zip(&sources)
            .map(|(file, source)| {
                digests
                    .read(source)
                    .map_err(|error| unreadable(file, error))
            })
            .collect()
    }
}

struct PickedFileDigests<'p> {
    page: &'p CpuStorage,
    asked: AskedFiles,
    done: u64,
    total: u64,
    shown: ShownPercent,
}

impl PickedFileDigests<'_> {
    fn read(&mut self, source: &Rc<dyn ByteSource>) -> Result<Sha256Digest, SourceError> {
        let mut digest = RunningDigest::default();
        let _read: u64 = visit_pieces(
            &SourceBody::new(Rc::clone(source)),
            &mut Scratch::new(READ_PIECE_LEN),
            |piece| {
                digest.update(piece);
                self.done += to_len(piece.len());
                if self.shown.advances_to(self.done, self.total) {
                    self.page.report(&Progress::CheckingPickedFiles {
                        asked: self.asked,
                        done: self.done,
                        total: self.total,
                    });
                }
                Ok::<(), SourceError>(())
            },
        )?;
        Ok(digest.finish())
    }
}
