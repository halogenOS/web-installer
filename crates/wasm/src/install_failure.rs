// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::borrow::Cow;
use std::error::Error;
use std::fmt;

use failure_text::cause_sentence;
use fastboot::{FastbootError, PrepareError};
use tsify::Ts;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::host::HostFailure;
use crate::host_link::LinkFailure;
use crate::page_failure::{InstallFailure, REPORT_DEFECT, page_failure};
use crate::phone_problem::InstallWay;
use crate::phone_refusal::PhoneRefusal;
use crate::release_files_failure::{FREE_STORAGE, ReleaseFilesError};

pub(crate) const PHONE_UNCHANGED: &str = "Nothing was written to your phone";
const PHONE_FAILED_NEXT_STEP: &str =
    "Leave the phone in fastbootd and plugged in, then run the install again.";

#[derive(Debug)]
pub(crate) enum InstallError {
    Page(HostFailure),
    Phone(FastbootError<LinkFailure>),
    Prepare(PrepareError),
    Files(ReleaseFilesError),
}

/// The browser did not delete stored files of an earlier run that the release of this run does not
/// use.
#[derive(Debug)]
pub(crate) struct FilesKept(pub(crate) HostFailure);

#[wasm_bindgen(js_name = phoneProblemFailure)]
#[must_use]
pub fn phone_problem_failure(
    #[wasm_bindgen(unchecked_param_type = "PhoneProblem")] problem: JsValue,
) -> Ts<InstallFailure> {
    match serde_wasm_bindgen::from_value(problem) {
        Ok(problem) => page_failure(
            PhoneRefusal::Unavailable(problem),
            problem.next_step(InstallWay::Flash),
        ),
        Err(error) => {
            InstallError::Page(HostFailure::contract_violation(error.to_string())).to_page_failure()
        }
    }
}

impl InstallError {
    pub(crate) fn to_page_failure(&self) -> Ts<InstallFailure> {
        page_failure(self, self.next_step())
    }

    fn next_step(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::Page(failure) if failure.is_storage_full() => FREE_STORAGE,
            Self::Page(_) | Self::Prepare(PrepareError::Read(_)) => {
                "Reload the page, then run the install again. If this happens again, report this \
                 text to us."
            }
            Self::Phone(FastbootError::Link(LinkFailure::Unavailable(problem))) => {
                problem.next_step(InstallWay::Flash)
            }
            Self::Phone(
                FastbootError::Link(LinkFailure::Contract(_))
                | FastbootError::OtherSlotUnread { .. },
            )
            | Self::Prepare(
                PrepareError::SparseImage { .. } | PrepareError::UserDataPartition(_),
            ) => REPORT_DEFECT,
            Self::Phone(_) => PHONE_FAILED_NEXT_STEP,
            Self::Files(failure) => return failure.next_step(),
        })
    }
}

impl FilesKept {
    pub(crate) fn to_install_failure(&self) -> InstallFailure {
        InstallFailure::new(
            self,
            "The next run deletes them. To delete them now, clear the data of this site in the \
             settings of the browser.",
        )
    }
}

impl fmt::Display for FilesKept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The browser did not delete stored files that this release does not use: {}",
            self.0
        )
    }
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Page(failure) => write!(f, "The browser failed: {failure}"),
            Self::Phone(FastbootError::Link(LinkFailure::Unavailable(problem))) => write!(
                f,
                "The phone became unusable while the page wrote the images: {}",
                problem.cause(InstallWay::Flash)
            ),
            Self::Phone(source) => write!(f, "The install stopped, because {source}"),
            Self::Prepare(source) => {
                write!(
                    f,
                    "The install stopped, because {source}. {PHONE_UNCHANGED}"
                )
            }
            Self::Files(failure) => write!(f, "{} {PHONE_UNCHANGED}", cause_sentence(failure)),
        }
    }
}

impl Error for InstallError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Page(source) => Some(source),
            Self::Phone(source) => Some(source),
            Self::Prepare(source) => Some(source),
            Self::Files(source) => Some(source),
        }
    }
}

impl From<HostFailure> for InstallError {
    fn from(failure: HostFailure) -> Self {
        Self::Page(failure)
    }
}

impl From<ReleaseFilesError> for InstallError {
    fn from(failure: ReleaseFilesError) -> Self {
        Self::Files(failure)
    }
}

impl From<PrepareError> for InstallError {
    fn from(error: PrepareError) -> Self {
        Self::Prepare(error)
    }
}

impl From<FastbootError<LinkFailure>> for InstallError {
    fn from(error: FastbootError<LinkFailure>) -> Self {
        Self::Phone(error)
    }
}
