// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;

use fastboot::{PhoneCheckFailure, PhoneMode, PhoneReturn, UnfitPartition, Unreported, Variable};
use release::{PhoneFact, ReleaseName};

use crate::refusal_failure::RefusalNextStep;

pub(crate) const RESTART_INTO_FASTBOOT: &str = "Restart the phone into fastboot mode.";

const UNREPORTED_VARIABLE: &str = "The phone did not report a value that the install checks:";
const LOW_BATTERY: &str = "The phone reports that its battery is too low for the install.";
const LOW_BATTERY_NEXT_STEP: &str = "Charge the phone.";
const PARTITIONS_UNFIT: &str = "Some images of the release are larger than their partitions \
    on this phone. Each partition shows the image size, then the partition size, in bytes:";
const TRANSFER_SIZE_TOO_SMALL: &str =
    "The phone accepts too few bytes in one transfer to send the images:";
const CONNECT_THE_PHONE_OF_THE_RELEASE: &str = "Connect the phone that you chose the release for, or \
    go back and choose the release for this phone.";
const UPDATE_THE_FIRMWARE: &str =
    "Update the firmware of the phone to a version that the release lists.";
const PHONE_CANNOT_TAKE_RELEASE: &str =
    "Report this text to us: this release does not install on this phone over USB.";
pub(crate) const NOT_IN_FASTBOOT_MODE: &str =
    "The phone is not in fastboot mode after the restart, so the page cannot check it.";
const NOT_BACK_IN_FASTBOOTD: &str = "The page cannot write the images to this phone. The phone \
    did not come back from the restart into fastbootd.";

#[derive(Debug)]
pub(crate) struct PhoneUnfit {
    pub(crate) device: ReleaseName,
    pub(crate) failure: PhoneCheckFailure,
}

impl PhoneUnfit {
    pub(crate) fn next_step(&self) -> RefusalNextStep {
        match &self.failure {
            PhoneCheckFailure::ProductUnreported(_)
            | PhoneCheckFailure::UnlockStateUnreported(_)
            | PhoneCheckFailure::BatteryUnreported(_)
            | PhoneCheckFailure::SlotUnreported(_)
            | PhoneCheckFailure::SlotCountUnreported { .. }
            | PhoneCheckFailure::PartitionSizeUnreported(_)
            | PhoneCheckFailure::TransferSizeUnreported(_) => RESTART_INTO_FASTBOOT.into(),
            PhoneCheckFailure::OtherProduct { .. } => CONNECT_THE_PHONE_OF_THE_RELEASE.into(),
            PhoneCheckFailure::RequirementsUnmet { unmet, .. } => {
                if unmet
                    .iter()
                    .any(|requirement| requirement.variable.identifies() == PhoneFact::Model)
                {
                    CONNECT_THE_PHONE_OF_THE_RELEASE.into()
                } else {
                    UPDATE_THE_FIRMWARE.into()
                }
            }
            PhoneCheckFailure::BootloaderLocked => {
                "On a computer, unlock the bootloader with the command fastboot flashing unlock. \
                 Unlocking erases all data on the phone."
                    .into()
            }
            PhoneCheckFailure::BatteryLow => LOW_BATTERY_NEXT_STEP.into(),
            PhoneCheckFailure::FastbootdRefused { .. }
            | PhoneCheckFailure::NotInFastbootd { .. } => RefusalNextStep::UseZip,
            PhoneCheckFailure::TooFewSlots { .. }
            | PhoneCheckFailure::SlotOutsideCount { .. }
            | PhoneCheckFailure::PartitionsUnfit { .. }
            | PhoneCheckFailure::TransferSizeTooSmall { .. } => PHONE_CANNOT_TAKE_RELEASE.into(),
        }
    }
}

impl fmt::Display for PhoneUnfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.failure {
            PhoneCheckFailure::ProductUnreported(unreported)
            | PhoneCheckFailure::UnlockStateUnreported(unreported)
            | PhoneCheckFailure::BatteryUnreported(unreported)
            | PhoneCheckFailure::SlotUnreported(unreported)
            | PhoneCheckFailure::SlotCountUnreported { unreported, .. }
            | PhoneCheckFailure::PartitionSizeUnreported(unreported)
            | PhoneCheckFailure::TransferSizeUnreported(unreported) => {
                write!(f, "{UNREPORTED_VARIABLE} ")?;
                write_unreported(f, unreported)?;
                f.write_str(".")
            }
            PhoneCheckFailure::OtherProduct { product } => write!(
                f,
                "The connected phone reports the product {product}, and the release for {} does \
                 not install on that product.",
                self.device
            ),
            PhoneCheckFailure::RequirementsUnmet { unmet, .. } => {
                f.write_str("The phone does not meet the requirements of the release:")?;
                for requirement in unmet {
                    write!(
                        f,
                        " {} must be one of {}, and the phone reports {}.",
                        requirement.variable,
                        requirement
                            .values
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", "),
                        requirement.reported.as_deref().unwrap_or("nothing")
                    )?;
                }
                Ok(())
            }
            PhoneCheckFailure::BootloaderLocked => {
                f.write_str("The bootloader of the phone is locked.")
            }
            PhoneCheckFailure::BatteryLow => f.write_str(LOW_BATTERY),
            PhoneCheckFailure::FastbootdRefused { message } => write!(
                f,
                "The page cannot write the images to this phone. The phone refused the command to \
                 restart into fastbootd: {detail}.",
                detail = RestartRefusalDetail(message)
            ),
            PhoneCheckFailure::NotInFastbootd {
                after_restart: PhoneReturn::CameBack(is_userspace),
            } => write!(
                f,
                "The page cannot write the images to this phone. The phone came back from the \
                 restart without fastbootd: {detail}.",
                detail = UserspaceDetail(is_userspace)
            ),
            PhoneCheckFailure::NotInFastbootd {
                after_restart: PhoneReturn::DidNotComeBack,
            } => f.write_str(NOT_BACK_IN_FASTBOOTD),
            PhoneCheckFailure::TooFewSlots { slot_count, .. } => write!(
                f,
                "The phone reports a slot count of {slot_count} and has no slot besides the one it \
                 starts from."
            ),
            PhoneCheckFailure::SlotOutsideCount { slot, slot_count } => write!(
                f,
                "The phone reports that it starts from slot {slot} and has {slot_count} slots, but \
                 slot {slot} is not one of them."
            ),
            PhoneCheckFailure::PartitionsUnfit { unfit, .. } => {
                f.write_str(PARTITIONS_UNFIT)?;
                unfit.iter().try_for_each(
                    |UnfitPartition {
                         partition,
                         image_size,
                         partition_size,
                     }| {
                        write!(f, " {partition}: {image_size}, {partition_size}.")
                    },
                )
            }
            PhoneCheckFailure::TransferSizeTooSmall { download_limit } => {
                write!(f, "{TRANSFER_SIZE_TOO_SMALL} {download_limit}.")
            }
        }
    }
}

/// The restart into fastbootd that a phone refused, with the message of its refusal when it sent
/// one.
struct RestartRefusalDetail<'a>(&'a str);

impl fmt::Display for RestartRefusalDetail<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: FAIL", PhoneMode::Fastbootd.restart_command())?;
        if self.0.is_empty() {
            Ok(())
        } else {
            write!(f, " {}", self.0)
        }
    }
}

/// The `is-userspace` that a phone reported after its restart into fastbootd, or why it reported
/// none.
struct UserspaceDetail<'a>(&'a Result<String, Unreported>);

impl fmt::Display for UserspaceDetail<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Ok(value) => write!(f, "{} is {value:?}", Variable::IsUserspace),
            Err(unreported) => write_unreported(f, unreported),
        }
    }
}

fn write_unreported(f: &mut fmt::Formatter<'_>, unreported: &Unreported) -> fmt::Result {
    write!(f, "getvar:{}", unreported.variable)?;
    match &unreported.refusal {
        Some(message) => write!(f, " ({message})"),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use fastboot::UnmetRequirement;

    use super::*;

    fn unfit(failure: PhoneCheckFailure) -> PhoneUnfit {
        PhoneUnfit {
            device: "spacewar".parse().unwrap(),
            failure,
        }
    }

    fn unmet_on(variables: &[&str]) -> PhoneUnfit {
        unfit(PhoneCheckFailure::RequirementsUnmet {
            product: "msmnile".to_owned(),
            unmet: variables
                .iter()
                .map(|variable| UnmetRequirement {
                    variable: variable.parse().unwrap(),
                    reported: None,
                    values: vec!["1".parse().unwrap()],
                })
                .collect(),
        })
    }

    #[test]
    fn a_phone_of_another_model_of_the_product_points_to_the_phone_or_release_choice() {
        let other_product = unfit(PhoneCheckFailure::OtherProduct {
            product: "sm8150".to_owned(),
        });
        for variables in [
            &["variant"][..],
            &["has-slot:system"],
            &["partition-type:op2"],
            &["version-baseband", "variant"],
        ] {
            assert_eq!(
                unmet_on(variables).next_step(),
                other_product.next_step(),
                "{variables:?}"
            );
        }
    }

    #[test]
    fn a_phone_with_other_firmware_only_points_to_a_firmware_update() {
        let other_product = unfit(PhoneCheckFailure::OtherProduct {
            product: "sm8150".to_owned(),
        });
        let firmware = unmet_on(&["version-bootloader", "version-baseband"]).next_step();
        assert_ne!(firmware, other_product.next_step());
        for variables in [&["version-bootloader"][..], &["version-baseband"]] {
            assert_eq!(unmet_on(variables).next_step(), firmware, "{variables:?}");
        }
        let RefusalNextStep::Text { text } = firmware else {
            panic!("a firmware refusal names its next step in words, got {firmware:?}");
        };
        assert!(text.contains("firmware"), "{text}");
    }

    fn refused_with(message: &str) -> PhoneUnfit {
        unfit(PhoneCheckFailure::FastbootdRefused {
            message: message.to_owned(),
        })
    }

    #[test]
    fn a_refused_restart_into_fastbootd_points_to_the_zip() {
        assert_eq!(
            refused_with("not supported").next_step(),
            RefusalNextStep::UseZip
        );
    }

    #[test]
    fn a_refused_restart_into_fastbootd_names_the_command_and_the_message_of_the_phone() {
        let cause = refused_with("not supported").to_string();
        assert!(
            cause.ends_with(": reboot-fastboot: FAIL not supported."),
            "{cause}"
        );
    }

    #[test]
    fn a_refused_restart_into_fastbootd_without_a_message_names_the_command_alone() {
        let cause = refused_with("").to_string();
        assert!(cause.ends_with(": reboot-fastboot: FAIL."), "{cause}");
    }

    #[test]
    fn a_phone_back_without_fastbootd_points_to_the_zip() {
        let failure = PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::CameBack(Ok("no".to_owned())),
        };
        assert_eq!(unfit(failure).next_step(), RefusalNextStep::UseZip);
    }

    #[test]
    fn a_phone_that_did_not_come_back_points_to_the_zip_and_names_no_reading() {
        let not_back = unfit(PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::DidNotComeBack,
        });
        assert_eq!(not_back.next_step(), RefusalNextStep::UseZip);
        assert_eq!(not_back.to_string(), NOT_BACK_IN_FASTBOOTD);
    }

    #[test]
    fn a_phone_back_without_fastbootd_names_the_value_it_reported() {
        let cause = unfit(PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::CameBack(Ok("no".to_owned())),
        })
        .to_string();
        assert!(cause.ends_with(": is-userspace is \"no\"."), "{cause}");
    }

    #[test]
    fn a_phone_back_without_is_userspace_names_the_refusal_of_the_phone() {
        let cause = unfit(PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::CameBack(Err(Unreported {
                variable: Variable::IsUserspace,
                refusal: Some("unknown variable".to_owned()),
            })),
        })
        .to_string();
        assert!(
            cause.ends_with(": getvar:is-userspace (unknown variable)."),
            "{cause}"
        );
    }
}
