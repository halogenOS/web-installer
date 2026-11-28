// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use byte_io::{ByteSource, SourceError};
use fastboot::{
    CheckedPhone, Fastboot, InstallEnd, InstallHost, InstallProgress, InstallSteps,
    PreparedInstall, ReleaseFiles, check_phone,
};
use release::PartitionName;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::host_link::{LinkFailure, PageLink};
use crate::images_for::ImagesFor;
use crate::install_failure::{FilesKept, InstallError};
use crate::page::{InstallPage, OpenFailure, Page, Storage};
use crate::phone_check_report::PhoneCheck;
use crate::phone_refusal::{PhoneRefusal, checked_phone_or_refusal};
use crate::progress::{InstallPlan, Progress};
use crate::release_images::store_checked_images;
use crate::releases::read_release_of_tag;
use crate::stored_files::StoredName;

/// Stores and checks the images of the release tagged `release_tag`, then checks the phone that
/// the page opens, until one passes, installs the images on it and reports the progress to
/// `page`.
///
/// # Errors
///
/// Fails with a [page failure](crate#failures) that describes the step that failed.
#[wasm_bindgen]
pub async fn install(page: InstallPage, release_tag: String) -> Result<(), JsValue> {
    run(&Page::new(page), &release_tag)
        .await
        .map_err(|failure| failure.to_page_failure().into())
}

async fn run(page: &Page, release_tag: &str) -> Result<(), InstallError> {
    page.report(&Progress::ReadingRelease);
    let (published, release) = read_release_of_tag(page.site(), release_tag).await?;
    let steps = InstallSteps::of(&release)?;
    page.report(&Progress::ReleaseRead(InstallPlan::of(
        &release,
        ImagesFor::Install,
        steps.steps(),
    )));
    store_checked_images(page, &release, &published, ImagesFor::Install).await?;
    let prepared = PreparedInstall::read(steps, &**page)?;
    page.report(&Progress::Connecting);
    let (fastboot, phone) = loop {
        match connect_checked_phone(page, &prepared).await? {
            Ok(connected) => break connected,
            Err(refusal) => page.report(&Progress::PhoneRefused {
                failure: refusal.to_install_failure(),
            }),
        }
    };
    let end = fastboot::install(
        &prepared,
        &phone,
        fastboot,
        &mut PageInstallHost(page.clone()),
    )
    .await?;
    let files_kept = page.remove_all_files().await.err().map(FilesKept);
    page.report(&Progress::Done {
        reboot_unconfirmed: match &end {
            InstallEnd::InRecovery => None,
            InstallEnd::RebootUnconfirmed(reason) => Some(reason.to_string()),
        },
        files_kept: files_kept.as_ref().map(FilesKept::to_install_failure),
    });
    Ok(())
}

/// Opens the phone that the person chooses and checks it for the install. A phone that cannot be
/// opened, does not answer the checks or fails one is refused, so that the person can connect it
/// again or another one.
async fn connect_checked_phone(
    page: &Page,
    prepared: &PreparedInstall<'_>,
) -> Result<Result<(Fastboot<PageLink>, CheckedPhone), PhoneRefusal>, InstallError> {
    let link = match page.open_phone().await {
        Ok(link) => link,
        Err(OpenFailure::Unavailable(problem)) => {
            return Ok(Err(PhoneRefusal::Unavailable(problem)));
        }
        Err(OpenFailure::Page(failure)) => return Err(InstallError::Page(failure)),
    };
    let messages = page.clone();
    let mut fastboot = Fastboot::new(
        link,
        Box::new(move |text| messages.show_phone_message(text)),
    );
    page.report(&Progress::Checking);
    let checked = check_phone(&mut fastboot, prepared, &mut |check| {
        page.report(&Progress::PhoneChecked(PhoneCheck::of(check)));
    })
    .await;
    Ok(
        checked_phone_or_refusal(checked, &prepared.release().parts().device)?
            .map(|phone| (fastboot, phone)),
    )
}

impl ReleaseFiles for Storage {
    fn image(&self, partition: &PartitionName) -> Result<Rc<dyn ByteSource>, SourceError> {
        open_stored_file(self, StoredName::Image(partition))
    }

    fn super_empty(&self) -> Result<Rc<dyn ByteSource>, SourceError> {
        open_stored_file(self, StoredName::SuperEmpty)
    }
}

fn open_stored_file(
    storage: &Storage,
    name: StoredName<'_>,
) -> Result<Rc<dyn ByteSource>, SourceError> {
    let stored = storage
        .open_stored(&name.to_string())
        .map_err(|unreadable| unreadable.source)?;
    Ok(Rc::new(stored))
}

struct PageInstallHost(Page);

impl InstallHost for PageInstallHost {
    type Link = PageLink;

    async fn reconnect(&mut self) -> Result<PageLink, LinkFailure> {
        self.0
            .reopen_phone()
            .await
            .map_err(|failure| match failure {
                OpenFailure::Unavailable(problem) => LinkFailure::Unavailable(problem),
                OpenFailure::Page(failure) => LinkFailure::Transfer(failure),
            })
    }

    fn report(&mut self, progress: InstallProgress<'_>) {
        self.0.report(&match progress {
            InstallProgress::Step { index, count, step } => {
                Progress::Installing { index, count, step }
            }
            InstallProgress::Sent { sent, total } => Progress::Sending { done: sent, total },
        });
    }
}
