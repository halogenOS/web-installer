// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;

use fastboot::{FastbootError, PhoneCheckFailure};
use release::ReleaseName;
use tsify::Ts;

use crate::host_link::LinkFailure;
use crate::install_failure::{InstallError, PHONE_UNCHANGED};
use crate::page_failure::{InstallFailure, page_failure};
use crate::phone_check_failure::{PhoneUnfit, RESTART_INTO_FASTBOOT};
use crate::phone_problem::{InstallWay, PhoneProblem};

/// Why the run does not install on the phone that the person connected. The run waits for the
/// next phone.
#[derive(Debug)]
pub(crate) enum PhoneRefusal {
    Unavailable(PhoneProblem),
    Phone(FastbootError<LinkFailure>),
    Unfit(PhoneUnfit),
}

impl PhoneRefusal {
    pub(crate) fn to_install_failure(&self) -> InstallFailure {
        InstallFailure::new(self, self.next_step())
    }

    pub(crate) fn to_page_failure(&self) -> Ts<InstallFailure> {
        page_failure(self, self.next_step())
    }

    fn next_step(&self) -> &'static str {
        match self {
            Self::Unavailable(problem)
            | Self::Phone(FastbootError::Link(LinkFailure::Unavailable(problem))) => {
                problem.next_step(InstallWay::Flash)
            }
            Self::Phone(_) => RESTART_INTO_FASTBOOT,
            Self::Unfit(unfit) => unfit.next_step(),
        }
    }
}

impl fmt::Display for PhoneRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(problem) => write!(
                f,
                "The phone cannot be used: {}",
                problem.cause(InstallWay::Flash)
            ),
            Self::Phone(source) => {
                write!(
                    f,
                    "The check of the phone stopped, because {source}. {PHONE_UNCHANGED}"
                )
            }
            Self::Unfit(unfit) => write!(f, "{unfit} {PHONE_UNCHANGED}"),
        }
    }
}

/// The phone that passed the checks for the release of `device`, or why the run refuses it. A link
/// that breaks its contract with the page is a defect, which ends the run.
pub(crate) fn checked_phone_or_refusal<P>(
    checked: Result<Result<P, PhoneCheckFailure>, FastbootError<LinkFailure>>,
    device: &ReleaseName,
) -> Result<Result<P, PhoneRefusal>, InstallError> {
    match checked {
        Ok(Ok(phone)) => Ok(Ok(phone)),
        Ok(Err(failure)) => Ok(Err(PhoneRefusal::Unfit(PhoneUnfit {
            device: device.clone(),
            failure,
        }))),
        Err(defect @ FastbootError::Link(LinkFailure::Contract(_))) => Err(defect.into()),
        Err(error) => Ok(Err(PhoneRefusal::Phone(error))),
    }
}

#[cfg(test)]
mod tests {
    use crate::host::HostFailure;

    use super::*;

    fn device() -> ReleaseName {
        "spacewar".parse().unwrap()
    }

    fn refusal(
        checked: Result<Result<(), PhoneCheckFailure>, FastbootError<LinkFailure>>,
    ) -> PhoneRefusal {
        checked_phone_or_refusal(checked, &device())
            .expect("the run goes on")
            .expect_err("the phone is refused")
    }

    fn link_failed(
        failure: LinkFailure,
    ) -> Result<Result<(), PhoneCheckFailure>, FastbootError<LinkFailure>> {
        Err(FastbootError::Link(failure))
    }

    #[test]
    fn a_phone_that_passed_the_checks_is_taken() {
        assert!(matches!(
            checked_phone_or_refusal(Ok(Ok(())), &device()),
            Ok(Ok(()))
        ));
    }

    #[test]
    fn a_link_that_breaks_its_contract_ends_the_run() {
        let checked = link_failed(LinkFailure::Contract(HostFailure::contract_violation(
            "no bytes",
        )));
        assert!(matches!(
            checked_phone_or_refusal(checked, &device()),
            Err(InstallError::Phone(FastbootError::Link(
                LinkFailure::Contract(_)
            )))
        ));
    }

    #[test]
    fn an_unavailable_phone_is_refused_with_the_next_step_of_its_problem() {
        let problem = PhoneProblem::InterfaceBusy;
        let refused = refusal(link_failed(LinkFailure::Unavailable(problem)));
        assert_eq!(refused.next_step(), problem.next_step(InstallWay::Flash));
    }

    #[test]
    fn a_phone_that_fails_a_command_is_refused_with_a_restart_into_fastboot() {
        let refused = refusal(Err(FastbootError::Failed {
            command: "getvar:product".to_owned(),
            message: "unknown command".to_owned(),
        }));
        assert_eq!(refused.next_step(), RESTART_INTO_FASTBOOT);
        assert_eq!(
            refused.to_string(),
            format!(
                "The check of the phone stopped, because getvar:product failed on the phone: \
                 unknown command. {PHONE_UNCHANGED}"
            )
        );
    }

    #[test]
    fn a_phone_that_fails_a_check_is_refused_as_unfit_for_the_release() {
        let refused = refusal(Ok(Err(PhoneCheckFailure::BatteryLow)));
        let PhoneRefusal::Unfit(unfit) = &refused else {
            panic!("the refusal names the failed check");
        };
        assert_eq!(unfit.failure, PhoneCheckFailure::BatteryLow);
        assert_eq!(unfit.device, device());
        assert_eq!(refused.next_step(), unfit.next_step());
        assert_eq!(refused.to_string(), format!("{unfit} {PHONE_UNCHANGED}"));
    }

    #[test]
    fn an_unavailable_phone_names_its_problem() {
        let problem = PhoneProblem::NotFound;
        assert_eq!(
            PhoneRefusal::Unavailable(problem).to_string(),
            format!(
                "The phone cannot be used: {}",
                problem.cause(InstallWay::Flash)
            )
        );
    }
}
