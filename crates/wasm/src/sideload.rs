// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use adb_sideload::{SideloadEnd, SideloadOutcome, SideloadProgress, sideload};
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::package::build_package;
use crate::page::{ChunkCompressors, SideloadPage, Storage};
use crate::page_failure::InstallFailure;
use crate::phone_problem::{OpenFailure, open_sideload_phone};
use crate::progress::{Progress, ShownPercent};
use crate::sideload_failure::{PhoneUnready, SideloadFailure};
use crate::stored_package::StoredPackage;

/// Builds the OTA package of the release tagged `release_tag` into page storage, then sends it to
/// each phone that the person chooses until one in the sideload of its recovery takes it, and
/// reports the progress to `page`. A phone that cannot take it gives the reason, and the run waits
/// for the next choice. Page storage keeps the stored images for the next run and removes the zip
/// when the install session ends.
///
/// # Errors
///
/// Fails with a [page failure](crate#failures) that describes the step that failed.
#[wasm_bindgen(js_name = sideloadPackage)]
pub async fn sideload_package(page: SideloadPage, release_tag: String) -> Result<(), JsValue> {
    let storage = Storage::new(page.clone().into());
    run(&page, &storage, &release_tag)
        .await
        .map(|files_kept| storage.report(&Progress::SideloadEnded { files_kept }))
        .map_err(|failure| failure.to_page_failure().into())
}

async fn run(
    page: &SideloadPage,
    storage: &Storage,
    release_tag: &str,
) -> Result<Option<InstallFailure>, SideloadFailure> {
    let compressors = ChunkCompressors::new(page.clone().into());
    let files_kept = build_package(storage, &compressors, release_tag, async |package| {
        StoredPackage::create(storage, package.size).await
    })
    .await?;
    let zip = StoredPackage::open(storage)?;
    storage.report(&Progress::Connecting);
    let end = loop {
        let unready = match open_sideload_phone(page, storage).await {
            Ok(link) => {
                let mut last_progress = None;
                let sent = sideload(
                    link,
                    &zip,
                    &mut reporter_of_sent_bytes(storage, &mut last_progress),
                )
                .await;
                match sent {
                    Ok(SideloadOutcome {
                        end,
                        closing: _closed_or_gone_once_the_phone_ended,
                    }) => break end,
                    Err(error) => PhoneUnready::of_sideload(error, last_progress)
                        .map_err(SideloadFailure::Phone)?,
                }
            }
            Err(OpenFailure::Unavailable(problem)) => PhoneUnready::Unavailable(problem),
            Err(OpenFailure::Page(failure)) => return Err(SideloadFailure::Page(failure)),
        };
        storage.report(&Progress::PhoneRefused {
            failure: unready.to_refusal_failure(),
            phone_may_show_install_result: unready.phone_may_show_install_result(),
        });
    };
    match end {
        SideloadEnd::Done => Ok(files_kept),
        SideloadEnd::Failed => Err(SideloadFailure::Refused),
    }
}

fn reporter_of_sent_bytes(
    storage: &Storage,
    last_progress: &mut Option<SideloadProgress>,
) -> impl FnMut(SideloadProgress) {
    let mut shown = ShownPercent::default();
    move |progress @ SideloadProgress { sent, size }| {
        *last_progress = Some(progress);
        if shown.advances_to(sent, size) {
            storage.report(&Progress::SendingPackage {
                done: sent,
                total: size,
            });
        }
    }
}
