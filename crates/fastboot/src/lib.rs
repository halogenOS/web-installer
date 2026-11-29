// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

#![forbid(unsafe_code)]

mod checked_image;
mod error;
mod flash_plan;
mod install;
mod phone_check;
mod protocol;
#[cfg(test)]
mod test_images;
mod variable;

pub use error::{FastbootError, PrepareError};
pub use flash_plan::{InstallStep, InstallSteps};
pub use install::{InstallEnd, InstallProgress, PreparedInstall, ReleaseFiles, install};
pub use phone_check::{
    CheckHost, CheckRefusal, CheckReport, CheckedPhone, PassedCheck, PhoneCheck, PhoneCheckFailure,
    PhoneMode, PhoneReturn, UnfitPartition, UnmetRequirement, check_phone,
};
pub use protocol::Fastboot;
pub use variable::{Unreported, Variable};
