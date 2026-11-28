// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use fastboot::{PassedCheck, PhoneCheckFailure, PhoneReturn};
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
    Fastbootd { is_userspace: UserspaceReading<'a> },
    Slot { current_slot: Option<&'a str> },
    Partitions { fit: Option<PartitionFit> },
    TransferSize { download_limit: Option<u32> },
}

#[wasm_bindgen(typescript_custom_section)]
const PHONE_CHECK_KIND_DECLARATION: &str = r#"export type PhoneCheckKind = PhoneReading["check"];"#;

/// What the check of fastbootd learned from the phone after its restart into fastbootd.
#[derive(Debug, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum UserspaceReading<'a> {
    Yes,
    Reported { value: &'a str },
    Unreported,
    RestartRefused,
    DidNotComeBack,
}

#[wasm_bindgen(typescript_custom_section)]
const USERSPACE_READING_KIND_DECLARATION: &str =
    r#"export type UserspaceReadingKind = UserspaceReading["kind"];"#;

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
            PassedCheck::Fastbootd => Self::Fastbootd {
                is_userspace: UserspaceReading::Yes,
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
            PhoneCheckFailure::FastbootdRefused { .. } => Self::Fastbootd {
                is_userspace: UserspaceReading::RestartRefused,
            },
            PhoneCheckFailure::NotInFastbootd { after_restart } => Self::Fastbootd {
                is_userspace: match after_restart {
                    PhoneReturn::CameBack(Ok(value)) => UserspaceReading::Reported { value },
                    PhoneReturn::CameBack(Err(_)) => UserspaceReading::Unreported,
                    PhoneReturn::DidNotComeBack => UserspaceReading::DidNotComeBack,
                },
            },
            PhoneCheckFailure::SlotUnreported(_) => Self::Slot { current_slot: None },
            PhoneCheckFailure::SlotCountUnreported { slot, .. }
            | PhoneCheckFailure::TooFewSlots { slot, .. }
            | PhoneCheckFailure::SlotOutsideCount { slot, .. } => Self::Slot {
                current_slot: Some(slot),
            },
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

#[cfg(test)]
mod tests {
    use fastboot::{Unreported, Variable};
    use serde_json::{Value, json};

    use super::*;

    fn reading_of(check: fastboot::PhoneCheck<'_>) -> Value {
        serde_json::to_value(PhoneCheck::of(check)).unwrap()["reading"].take()
    }

    fn is_userspace_of(failure: &PhoneCheckFailure) -> Value {
        reading_of(Err(failure))["isUserspace"].take()
    }

    #[test]
    fn a_passed_check_of_fastbootd_reads_yes() {
        assert_eq!(
            reading_of(Ok(&PassedCheck::Fastbootd)),
            json!({"check": "fastbootd", "isUserspace": {"kind": "yes"}})
        );
    }

    #[test]
    fn a_refused_restart_into_fastbootd_reads_as_refused() {
        let failure = PhoneCheckFailure::FastbootdRefused {
            message: "not supported".to_owned(),
        };
        assert_eq!(
            is_userspace_of(&failure),
            json!({"kind": "restart_refused"})
        );
    }

    #[test]
    fn a_phone_back_without_fastbootd_reads_the_value_it_reported() {
        let failure = PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::CameBack(Ok("no".to_owned())),
        };
        assert_eq!(
            is_userspace_of(&failure),
            json!({"kind": "reported", "value": "no"})
        );
    }

    #[test]
    fn a_phone_back_without_is_userspace_reads_as_unreported() {
        let failure = PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::CameBack(Err(Unreported {
                variable: Variable::IsUserspace,
                refusal: None,
            })),
        };
        assert_eq!(is_userspace_of(&failure), json!({"kind": "unreported"}));
    }

    #[test]
    fn a_phone_that_did_not_come_back_in_fastbootd_reads_as_not_back() {
        let failure = PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::DidNotComeBack,
        };
        assert_eq!(
            is_userspace_of(&failure),
            json!({"kind": "did_not_come_back"})
        );
    }
}
