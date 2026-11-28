// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::pin::pin;
use std::rc::Rc;

use byte_io::{ByteSource, READ_PIECE_LEN, Scratch, SourceBody, SourceError, to_len, visit_pieces};
use futures_util::future::{Either, LocalBoxFuture, select};
use futures_util::stream::FuturesUnordered;
use futures_util::{FutureExt, StreamExt};
use release::StockPackage;
use serde::{Deserialize, Serialize};
use sha256::{RunningDigest, Sha256Digest};
use tsify::Tsify;
use wasm_bindgen::JsValue;

use crate::cpu_job::{CpuWork, JobFile, run_on_cpu};
use crate::cpu_page::CpuStorage;
use crate::host::HostFailure;
use crate::page::{PickedPageFile, Storage};
use crate::pick_refusal::{PickReadFault, PickRefusal};
use crate::pick_screen::{AskedPlace, PickId, PickScreen, PickTaken};
use crate::progress::{Progress, ShownPercent};
use crate::release_files_failure::ReleaseFilesError;
use crate::shown_size::ShownSize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AskedFiles {
    StockFirmware,
    ReleaseFiles,
}

impl AskedFiles {
    pub(crate) fn known_by_size(self) -> bool {
        match self {
            Self::StockFirmware => true,
            Self::ReleaseFiles => false,
        }
    }
}

#[derive(Debug, Serialize, Tsify)]
pub(crate) struct AskedFile<'a> {
    pub(crate) file_name: &'a str,
    pub(crate) address: &'a str,
    pub(crate) sha256: Sha256Digest,
    #[serde(rename = "shown_size")]
    #[tsify(type = "string")]
    pub(crate) size: ShownSize,
}

impl<'a> From<&'a StockPackage> for AskedFile<'a> {
    fn from(package: &'a StockPackage) -> Self {
        Self {
            file_name: package.file_name.as_str(),
            address: package.address.as_str(),
            sha256: package.sha256,
            size: ShownSize(package.size),
        }
    }
}

pub(crate) struct AskedGroup<'a> {
    pub(crate) kind: AskedFiles,
    pub(crate) files: &'a [AskedFile<'a>],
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

type ContentCheck<'s> = LocalBoxFuture<'s, CheckedPick>;

type CheckedPick = (PickId, Picked, Result<PickedContent, ReleaseFilesError>);

enum PickEvent {
    Dialog(Result<Vec<PickedPageFile>, HostFailure>),
    Checked(CheckedPick),
}

pub(crate) async fn pick_asked_files(
    storage: &Storage,
    groups: &[AskedGroup<'_>],
    mut on_chosen: impl FnMut(AskedPlace, Picked),
) -> Result<(), ReleaseFilesError> {
    let mut screen = PickScreen::new(groups);
    let mut checks = FuturesUnordered::<ContentCheck<'_>>::new();
    let mut dialog = pin!(storage.picked_files());
    while !screen.every_file_chosen() {
        storage.report(&screen.progress());
        let event = if checks.is_empty() {
            PickEvent::Dialog(dialog.as_mut().await)
        } else {
            match select(dialog.as_mut(), checks.next()).await {
                Either::Left((picks, _checks_go_on)) => PickEvent::Dialog(picks),
                Either::Right((checked, _dialog_stays_open)) => {
                    PickEvent::Checked(checked.expect("a set of running checks yields a check"))
                }
            }
        };
        match event {
            PickEvent::Dialog(picks) => {
                dialog.set(storage.picked_files());
                screen.open_dialog();
                for PickedPageFile { name, file } in picks? {
                    let bytes: Rc<dyn ByteSource> = match storage.read_file(&file) {
                        Ok(source) => Rc::new(source),
                        Err(source) => {
                            let Some(fault) = PickReadFault::of_fixable(&source) else {
                                return Err(ReleaseFilesError::PickedRead { name, source });
                            };
                            screen.refuse(name, PickRefusal::Unreadable(fault));
                            continue;
                        }
                    };
                    let picked = Picked { name, file, bytes };
                    match screen.take(picked.name.clone(), picked.bytes.len()) {
                        Some(PickTaken::Chosen(place)) => on_chosen(place, picked),
                        Some(PickTaken::ContentToRead(pick)) => {
                            checks.push(check_content(storage, pick, picked));
                        }
                        None => {}
                    }
                }
            }
            PickEvent::Checked((pick, picked, content)) => {
                if let Some(place) = screen.end_check(pick, content?) {
                    on_chosen(place, picked);
                }
            }
        }
    }
    drop(checks);
    storage.report(&Progress::PickedFilesAccepted);
    Ok(())
}

fn check_content(storage: &Storage, pick: PickId, picked: Picked) -> ContentCheck<'_> {
    async move {
        let read = PickedFileRead {
            pick,
            file: picked.job_file(),
        };
        let content = run_on_cpu(storage, read).await;
        (pick, picked, content)
    }
    .boxed_local()
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct PickedFileRead {
    pick: PickId,
    file: JobFile,
}

#[derive(Deserialize, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum PickedContent {
    Read { sha256: Sha256Digest },
    Unreadable { fault: PickReadFault },
}

impl CpuWork for PickedFileRead {
    type Reply = PickedContent;

    async fn run(self, page: &CpuStorage) -> Result<PickedContent, ReleaseFilesError> {
        match page
            .read_job_file(&self.file)
            .and_then(|source| self.read_digest(page, Rc::new(source)))
        {
            Ok(sha256) => Ok(PickedContent::Read { sha256 }),
            Err(source) => PickReadFault::of_fixable(&source)
                .map(|fault| PickedContent::Unreadable { fault })
                .ok_or_else(|| self.file.wrap_read_error(source)),
        }
    }
}

impl PickedFileRead {
    fn read_digest(
        &self,
        page: &CpuStorage,
        source: Rc<dyn ByteSource>,
    ) -> Result<Sha256Digest, SourceError> {
        let total = source.len();
        let (mut done, mut shown) = (0, ShownPercent::default());
        let mut digest = RunningDigest::default();
        let _read: u64 = visit_pieces(
            &SourceBody::new(source),
            &mut Scratch::new(READ_PIECE_LEN),
            |piece| {
                digest.update(piece);
                done += to_len(piece.len());
                if shown.advances_to(done, total) {
                    page.report(&Progress::CheckingPickedFile {
                        pick: self.pick,
                        done,
                        total,
                    });
                }
                Ok::<(), SourceError>(())
            },
        )?;
        Ok(digest.finish())
    }
}
