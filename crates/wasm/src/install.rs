// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use byte_io::{ByteSource, SourceError};
use fastboot::{
    CheckHost, CheckReport, CheckedPhone, Fastboot, InstallEnd, InstallProgress, InstallSteps,
    PhoneReturn, PreparedInstall, ReleaseFiles, check_phone,
};
use release::PartitionName;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::host_link::{LinkFailure, PageLink};
use crate::images_for::ImagesFor;
use crate::install_failure::InstallError;
use crate::page::{InstallPage, Page, Storage};
use crate::phone_check_report::PhoneCheck;
use crate::phone_problem::OpenFailure;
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
    page.report(&Progress::ReleaseRead(InstallPlan::of_install(&steps)));
    let files_kept = store_checked_images(page, &release, &published, ImagesFor::Install).await?;
    let prepared = PreparedInstall::read(steps, &**page)?;
    page.report(&Progress::Connecting);
    let phone = loop {
        match connect_checked_phone(page, &prepared).await? {
            Ok(phone) => break phone,
            Err(refusal) => page.report(&Progress::PhoneRefused {
                failure: refusal.to_refusal_failure(),
                phone_may_show_install_result: false,
            }),
        }
    };
    let end = fastboot::install(&prepared, phone, &mut |progress| {
        page.report(&match progress {
            InstallProgress::Step { index, count, step } => Progress::Installing {
                index,
                count,
                step: step.into(),
            },
            InstallProgress::Sent { sent, total } => Progress::Sending { done: sent, total },
        });
    })
    .await?;
    page.report(&Progress::Done {
        reboot_unconfirmed: match &end {
            InstallEnd::InRecovery => None,
            InstallEnd::RebootUnconfirmed(reason) => Some(reason.to_string()),
        },
        files_kept,
    });
    Ok(())
}

/// Opens the phone that the person chooses and checks it for the install, which restarts it into
/// fastbootd. A phone that cannot be opened, does not answer the checks, does not come back after a
/// restart or fails a check is refused, so that the person can connect it again or another one.
async fn connect_checked_phone(
    page: &Page,
    prepared: &PreparedInstall<'_>,
) -> Result<Result<CheckedPhone<PageLink>, PhoneRefusal>, InstallError> {
    let link = match page.open_phone().await {
        Ok(link) => link,
        Err(OpenFailure::Unavailable(problem)) => {
            return Ok(Err(PhoneRefusal::Unavailable(problem)));
        }
        Err(OpenFailure::Page(failure)) => return Err(InstallError::Page(failure)),
    };
    let messages = page.clone();
    let fastboot = Fastboot::new(
        link,
        Box::new(move |text| messages.show_phone_message(text)),
    );
    page.report(&Progress::Checking);
    let checked = check_phone(fastboot, prepared, &mut PageCheckHost(page)).await;
    checked_phone_or_refusal(checked, &prepared.release().parts().device)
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

struct PageCheckHost<'p>(&'p Page);

impl CheckHost for PageCheckHost<'_> {
    type Link = PageLink;

    async fn reconnect(&mut self) -> Result<PhoneReturn<PageLink>, LinkFailure> {
        self.0
            .reopen_phone()
            .await
            .map_err(|failure| match failure {
                OpenFailure::Unavailable(problem) => LinkFailure::Unavailable(problem),
                OpenFailure::Page(failure) => LinkFailure::Transfer(failure),
            })
    }

    fn report(&mut self, report: CheckReport<'_>) {
        match report {
            CheckReport::Restarting(mode) => {
                self.0
                    .report(&Progress::PhoneRestarting { into: mode.into() });
            }
            CheckReport::Checked(check) => {
                self.0
                    .report(&Progress::PhoneChecked(PhoneCheck::of(check)));
            }
        }
    }
}
