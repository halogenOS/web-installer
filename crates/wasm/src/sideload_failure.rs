// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::borrow::Cow;
use std::error::Error;
use std::{fmt, io};

use adb_sideload::{DeviceState, ProtocolBreach, SideloadError, SideloadProgress};
use tsify::Ts;

use crate::host::HostFailure;
use crate::host_link::LinkFailure;
use crate::package_failure::PackageFailure;
use crate::page_failure::{InstallFailure, REPORT_DEFECT, page_failure};
use crate::phone_problem::{InstallWay, PhoneProblem};
use crate::refusal_failure::RefusalFailure;
use crate::release_files_failure::ReleaseFilesError;

const UNREADY: &str = "The phone cannot take the zip";
const RESTART_INTO_APPLY_UPDATE: &str =
    "Restart the phone into the recovery, choose \"Apply update\", then connect the phone again.";
const RELOAD_AND_SIDELOAD_AGAIN: &str =
    "Reload the page, then run the sideload again. If this happens again, report this text to us.";

/// Why the chosen phone cannot take the zip now. The run keeps the zip and waits for the next
/// phone that the person chooses.
#[derive(Debug)]
pub(crate) enum PhoneUnready {
    Unavailable(PhoneProblem),
    AuthorizationAsked,
    InSystem,
    InRecoveryMenu,
    InRescue,
    InOtherState(DeviceState),
    UnknownState(String),
    ServiceRefused,
    /// The link broke while the page sent the zip, as when the cable comes out or the recovery
    /// leaves its sideload. The next phone gets the zip from its start.
    Interrupted(SideloadError<LinkFailure>),
    /// The link broke after the page sent every block of the zip. The recovery reads blocks again
    /// while it installs, so the install may have finished or stopped.
    InterruptedAfterZipSent(SideloadError<LinkFailure>),
}

impl PhoneUnready {
    /// The reason that a new phone choice may cure, or the error itself when none can.
    /// `last_progress` is the last progress that the sideload reported before `error`.
    pub(crate) fn of_sideload(
        error: SideloadError<LinkFailure>,
        last_progress: Option<SideloadProgress>,
    ) -> Result<Self, SideloadError<LinkFailure>> {
        match error {
            SideloadError::AuthorizationRequested => Ok(Self::AuthorizationAsked),
            SideloadError::NotInSideload(DeviceState::Device) => Ok(Self::InSystem),
            SideloadError::NotInSideload(DeviceState::Recovery) => Ok(Self::InRecoveryMenu),
            SideloadError::NotInSideload(DeviceState::Rescue) => Ok(Self::InRescue),
            SideloadError::NotInSideload(state) => Ok(Self::InOtherState(state)),
            SideloadError::UnknownDeviceState(state) => Ok(Self::UnknownState(state)),
            SideloadError::ServiceRefused => Ok(Self::ServiceRefused),
            error @ (SideloadError::Link(LinkFailure::Transfer(_))
            | SideloadError::Protocol(ProtocolBreach::StreamClosed)) => Ok(
                if last_progress.is_some_and(SideloadProgress::every_block_sent) {
                    Self::InterruptedAfterZipSent(error)
                } else {
                    Self::Interrupted(error)
                },
            ),
            error => Err(error),
        }
    }

    pub(crate) fn to_refusal_failure(&self) -> RefusalFailure {
        RefusalFailure::new(self, self.next_step().into())
    }

    pub(crate) fn phone_may_show_install_result(&self) -> bool {
        matches!(self, Self::InterruptedAfterZipSent(_))
    }

    fn next_step(&self) -> &'static str {
        match self {
            Self::Unavailable(problem) => problem.next_step(InstallWay::Sideload),
            Self::AuthorizationAsked => {
                "If the phone runs its system, restart it into the recovery. Choose \"Apply \
                 update\" in the recovery menu, then connect the phone again."
            }
            Self::InSystem | Self::InRescue | Self::InOtherState(_) | Self::UnknownState(_) => {
                RESTART_INTO_APPLY_UPDATE
            }
            Self::InRecoveryMenu => {
                "Choose \"Apply update\" on the phone, then connect the phone again."
            }
            Self::ServiceRefused => {
                "Choose \"Apply update\" on the phone again, or install the release with \"Flash \
                 over USB\"."
            }
            Self::Interrupted(_) => {
                "The page still has the zip and waits for the phone. Plug in the USB cable, choose \
                 \"Apply update\" on the phone, then connect the phone again."
            }
            Self::InterruptedAfterZipSent(_) => {
                "Look at the phone screen for the result. If the install stopped, plug in the USB \
                 cable, choose \"Apply update\" on the phone, then connect the phone again."
            }
        }
    }
}

impl fmt::Display for PhoneUnready {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Interrupted(_) => f.write_str(
                "The zip did not reach the phone: the USB cable came out or the recovery left the \
                 sideload while the page sent the zip",
            ),
            Self::InterruptedAfterZipSent(_) => f.write_str(
                "The connection ended: the page sent the whole zip and cannot detect whether the \
                 install finishes or stops",
            ),
            Self::Unavailable(problem) => {
                write!(f, "{UNREADY}: {}", problem.cause(InstallWay::Sideload))
            }
            Self::AuthorizationAsked => {
                write!(
                    f,
                    "{UNREADY}: the phone asks this computer for authorization, so it is not in \
                     the sideload of its recovery"
                )
            }
            Self::InSystem => write!(
                f,
                "{UNREADY}: the phone runs its system with USB debugging allowed"
            ),
            Self::InRecoveryMenu => write!(
                f,
                "{UNREADY}: you have not chosen \"Apply update\" in the recovery menu on the phone"
            ),
            Self::InRescue => write!(
                f,
                "{UNREADY}: the phone is in the rescue mode of the recovery"
            ),
            Self::InOtherState(state) => {
                write!(f, "{UNREADY}: the phone reports that its state is {state}")
            }
            Self::UnknownState(state) => {
                write!(f, "{UNREADY}: the phone reports that its state is {state}")
            }
            Self::ServiceRefused => write!(
                f,
                "{UNREADY}: the recovery on the phone did not start the sideload"
            ),
        }
    }
}

impl Error for PhoneUnready {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Interrupted(source) | Self::InterruptedAfterZipSent(source) => Some(source),
            Self::Unavailable(_)
            | Self::AuthorizationAsked
            | Self::InSystem
            | Self::InRecoveryMenu
            | Self::InRescue
            | Self::InOtherState(_)
            | Self::UnknownState(_)
            | Self::ServiceRefused => None,
        }
    }
}

/// Why a sideload run stopped.
#[derive(Debug)]
pub(crate) enum SideloadFailure {
    Package(PackageFailure),
    Page(HostFailure),
    Phone(SideloadError<LinkFailure>),
    /// The recovery ended the sideload as failed.
    Refused,
}

impl SideloadFailure {
    pub(crate) fn to_page_failure(&self) -> Ts<InstallFailure> {
        page_failure(self, self.next_step())
    }

    fn next_step(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::Package(failure) => return build_next_step(failure),
            Self::Page(_) | Self::Phone(SideloadError::Read(_)) => RELOAD_AND_SIDELOAD_AGAIN,
            Self::Phone(_) => REPORT_DEFECT,
            Self::Refused => {
                "Install the release with \"Flash over USB\" to get its recovery on the phone."
            }
        })
    }
}

impl fmt::Display for SideloadFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Package(PackageFailure::Differs(difference)) => difference.fmt(f),
            Self::Package(failure) => failure.fmt(f),
            Self::Page(failure) => write!(f, "The browser failed: {failure}"),
            Self::Phone(source) => write!(f, "The install stopped, because {source}"),
            Self::Refused => {
                f.write_str("The recovery on the phone reports that the install failed")
            }
        }
    }
}

impl Error for SideloadFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Package(source) => Some(source),
            Self::Page(source) => Some(source),
            Self::Phone(source) => Some(source),
            Self::Refused => None,
        }
    }
}

impl From<PackageFailure> for SideloadFailure {
    fn from(failure: PackageFailure) -> Self {
        Self::Package(failure)
    }
}

/// The next step after a failed build of the zip, with the action of the sideload where the
/// next step of the zip way names its file or its download.
fn build_next_step(failure: &PackageFailure) -> Cow<'static, str> {
    Cow::Borrowed(match failure {
        PackageFailure::ImagesUnreadable(_) | PackageFailure::Compression(_) => {
            RELOAD_AND_SIDELOAD_AGAIN
        }
        PackageFailure::StoredImageSizeDiffers { .. } => {
            "Run the sideload again so the images of the release are right on the next run."
        }
        PackageFailure::Files(ReleaseFilesError::StoreWrite { source, .. })
            if source.kind() == io::ErrorKind::QuotaExceeded =>
        {
            "Free space on this computer, or leave private browsing if you are using it, then run \
             the sideload again."
        }
        PackageFailure::Files(
            ReleaseFilesError::StoreWrite { .. } | ReleaseFilesError::Stored(_),
        ) => RELOAD_AND_SIDELOAD_AGAIN,
        failure => return failure.next_step(),
    })
}

#[cfg(test)]
mod tests {
    use sha256::Sha256Digest;

    use super::*;
    use crate::package_failure::PackageDifference;

    fn link_failure() -> LinkFailure {
        LinkFailure::Transfer(HostFailure::contract_violation(
            "NotFoundError: the phone left",
        ))
    }

    #[test]
    fn a_phone_in_another_state_or_a_link_that_broke_waits_for_the_next_phone() {
        let waits = [
            SideloadError::AuthorizationRequested,
            SideloadError::NotInSideload(DeviceState::Device),
            SideloadError::NotInSideload(DeviceState::Recovery),
            SideloadError::NotInSideload(DeviceState::Rescue),
            SideloadError::NotInSideload(DeviceState::Bootloader),
            SideloadError::UnknownDeviceState("charging".to_owned()),
            SideloadError::ServiceRefused,
            SideloadError::Link(link_failure()),
            SideloadError::Protocol(ProtocolBreach::StreamClosed),
        ]
        .map(|error| PhoneUnready::of_sideload(error, None).map(|unready| unready.to_string()));

        assert!(waits.iter().all(Result::is_ok), "{waits:?}");
        assert_eq!(
            PhoneUnready::of_sideload(SideloadError::NotInSideload(DeviceState::Bootloader), None)
                .map(|unready| unready.to_string())
                .ok(),
            Some(
                "The phone cannot take the zip: the phone reports that its state is bootloader"
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_link_that_broke_after_every_block_went_out_may_have_left_the_zip_on_the_phone() {
        let progress = |sent| Some(SideloadProgress { sent, size: 3 });
        let breaks = || {
            [
                SideloadError::Link(link_failure()),
                SideloadError::Protocol(ProtocolBreach::StreamClosed),
            ]
        };

        for error in breaks() {
            assert!(matches!(
                PhoneUnready::of_sideload(error, progress(3)),
                Ok(PhoneUnready::InterruptedAfterZipSent(_))
            ));
        }
        for last_progress in [progress(2), None] {
            for error in breaks() {
                assert!(matches!(
                    PhoneUnready::of_sideload(error, last_progress),
                    Ok(PhoneUnready::Interrupted(_))
                ));
            }
        }
    }

    #[test]
    fn only_a_link_that_broke_after_every_block_went_out_lets_the_phone_show_the_install_result() {
        let every_block_sent = Some(SideloadProgress { sent: 3, size: 3 });
        let shows_result = |error, last_progress| {
            PhoneUnready::of_sideload(error, last_progress)
                .map(|unready| unready.phone_may_show_install_result())
                .ok()
        };

        assert_eq!(
            shows_result(SideloadError::Link(link_failure()), every_block_sent),
            Some(true)
        );
        assert_eq!(
            shows_result(
                SideloadError::Protocol(ProtocolBreach::StreamClosed),
                every_block_sent
            ),
            Some(true)
        );
        assert_eq!(
            shows_result(SideloadError::Link(link_failure()), None),
            Some(false)
        );
        for error in [
            SideloadError::AuthorizationRequested,
            SideloadError::NotInSideload(DeviceState::Recovery),
            SideloadError::UnknownDeviceState("charging".to_owned()),
            SideloadError::ServiceRefused,
        ] {
            assert_eq!(shows_result(error, every_block_sent), Some(false));
        }
        assert!(!PhoneUnready::Unavailable(PhoneProblem::NoWebUsb).phone_may_show_install_result());
    }

    #[test]
    fn a_zip_that_differs_from_the_release_names_no_chosen_file() {
        let failure = SideloadFailure::Package(PackageFailure::Differs(PackageDifference {
            listed: Sha256Digest::of(b"listed"),
            listed_size: 2,
            found: Sha256Digest::of(b"found"),
            found_size: 1,
        }));

        assert!(!failure.to_string().contains("chosen file"), "{failure}");
        assert_eq!(failure.next_step(), "Report this text to us.");
    }

    #[test]
    fn a_stored_zip_that_cannot_be_written_asks_for_free_space_only_when_storage_is_full() {
        let write_failure = |failure: HostFailure| {
            SideloadFailure::Package(PackageFailure::of_file_write(
                Some("package.zip"),
                failure.into(),
            ))
        };

        assert_eq!(
            write_failure(HostFailure::storage_full("No space left.")).next_step(),
            "Free space on this computer, or leave private browsing if you are using it, then \
             run the sideload again."
        );
        assert_eq!(
            write_failure(HostFailure::contract_violation("The file closed.")).next_step(),
            RELOAD_AND_SIDELOAD_AGAIN
        );
    }

    #[test]
    fn a_broken_protocol_or_contract_stops_the_run() {
        let stops = [
            SideloadError::Protocol(ProtocolBreach::NoMaxPayload),
            SideloadError::Link(LinkFailure::Contract(HostFailure::contract_violation(
                "receive must return a Uint8Array",
            ))),
        ];

        for error in stops {
            assert!(PhoneUnready::of_sideload(error, None).is_err());
        }
    }
}
