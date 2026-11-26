// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use fastboot::{PassedCheck, PhoneCheckFailure};
use serde::Serialize;
use tsify::Tsify;
use wasm_bindgen::prelude::wasm_bindgen;

#[derive(Debug, Serialize, Tsify)]
pub(crate) struct PhoneCheck<'a> {
    verdict: CheckVerdict,
    reading: PhoneReading<'a>,
}

#[derive(Clone, Copy, Debug, Serialize, Tsify)]
#[serde(rename_all = "snake_case")]
enum CheckVerdict {
    Passed,
    Failed,
}

#[derive(Clone, Copy, Debug, Serialize, Tsify)]
#[serde(rename_all = "snake_case")]
enum PhoneAnswer {
    Yes,
    No,
}

#[derive(Debug, Serialize, Tsify)]
#[serde(
    tag = "check",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum PhoneReading<'a> {
    Model { product: Option<&'a str> },
    Bootloader { unlocked: Option<PhoneAnswer> },
    Battery { soc_ok: Option<PhoneAnswer> },
    Slot { current_slot: Option<&'a str> },
    Partitions { fit: Option<PartitionFit> },
    TransferSize { download_limit: Option<u32> },
}

#[wasm_bindgen(typescript_custom_section)]
const PHONE_CHECK_KIND_DECLARATION: &str = r#"export type PhoneCheckKind = PhoneReading["check"];"#;

#[derive(Debug, Serialize, Tsify)]
struct PartitionFit {
    fitting: usize,
    count: usize,
}

impl<'a> PhoneCheck<'a> {
    pub(crate) fn of(check: fastboot::PhoneCheck<'a>) -> Self {
        match check {
            Ok(passed) => Self {
                verdict: CheckVerdict::Passed,
                reading: PhoneReading::of_passed(passed),
            },
            Err(failure) => Self {
                verdict: CheckVerdict::Failed,
                reading: PhoneReading::of_failure(failure),
            },
        }
    }
}

impl<'a> PhoneReading<'a> {
    fn of_passed(check: &'a PassedCheck) -> Self {
        match check {
            PassedCheck::Model { product } => Self::Model {
                product: Some(product),
            },
            PassedCheck::Bootloader => Self::Bootloader {
                unlocked: Some(PhoneAnswer::Yes),
            },
            PassedCheck::Battery => Self::Battery {
                soc_ok: Some(PhoneAnswer::Yes),
            },
            PassedCheck::Slot { slot } => Self::Slot {
                current_slot: Some(slot),
            },
            PassedCheck::Partitions { count } => Self::Partitions {
                fit: Some(PartitionFit {
                    fitting: *count,
                    count: *count,
                }),
            },
            PassedCheck::TransferSize { download_limit } => Self::TransferSize {
                download_limit: Some(*download_limit),
            },
        }
    }

    fn of_failure(failure: &'a PhoneCheckFailure) -> Self {
        match failure {
            PhoneCheckFailure::ProductUnreported(_) => Self::Model { product: None },
            PhoneCheckFailure::OtherProduct { product }
            | PhoneCheckFailure::RequirementsUnmet { product, .. } => Self::Model {
                product: Some(product),
            },
            PhoneCheckFailure::UnlockStateUnreported(_) => Self::Bootloader { unlocked: None },
            PhoneCheckFailure::BootloaderLocked => Self::Bootloader {
                unlocked: Some(PhoneAnswer::No),
            },
            PhoneCheckFailure::BatteryUnreported(_) => Self::Battery { soc_ok: None },
            PhoneCheckFailure::BatteryLow => Self::Battery {
                soc_ok: Some(PhoneAnswer::No),
            },
            PhoneCheckFailure::SlotUnreported(_) => Self::Slot { current_slot: None },
            PhoneCheckFailure::PartitionSizeUnreported(_) => Self::Partitions { fit: None },
            PhoneCheckFailure::PartitionsUnfit { unfit, count } => Self::Partitions {
                fit: Some(PartitionFit {
                    fitting: count - unfit.len(),
                    count: *count,
                }),
            },
            PhoneCheckFailure::TransferSizeUnreported(_) => Self::TransferSize {
                download_limit: None,
            },
            PhoneCheckFailure::TransferSizeTooSmall { download_limit } => Self::TransferSize {
                download_limit: Some(*download_limit),
            },
        }
    }
}
