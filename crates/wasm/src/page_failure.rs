// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::borrow::Cow;
use std::fmt::Display;

use failure_text::cause_sentence;
use serde::Serialize;
use tsify::{Ts, Tsify};

pub(crate) const REPORT_DEFECT: &str = "This is a defect of the installer. Report this text to us.";

#[derive(Debug, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct InstallFailure {
    cause: String,
    #[tsify(type = "string")]
    next_step: Cow<'static, str>,
}

impl InstallFailure {
    pub(crate) fn new(cause: impl Display, next_step: impl Into<Cow<'static, str>>) -> Self {
        Self {
            cause: cause_sentence(cause),
            next_step: next_step.into(),
        }
    }
}

pub(crate) fn page_failure(
    cause: impl Display,
    next_step: impl Into<Cow<'static, str>>,
) -> Ts<InstallFailure> {
    InstallFailure::new(cause, next_step)
        .into_ts()
        .expect("an install failure is two texts")
}
