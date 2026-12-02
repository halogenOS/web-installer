// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;
use std::future::Future;

use bulk_link::Link;
use release::{Release, RequiredValue, RequiredVariable};

use sparse_image::{BLOCK_LEN, min_split_len};

use crate::flash_plan::{PhoneSlots, flash_target, other_slot};
use crate::protocol::{Command, download_limit};
use crate::variable::YesNo;
use crate::{Fastboot, FastbootError, PreparedInstall, Unreported, Variable};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PassedCheck {
    Model { product: String },
    Bootloader,
    Battery,
    Fastbootd,
    Slot { slot: String },
    Partitions { count: usize },
    TransferSize { download_limit: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PhoneCheckFailure {
    ProductUnreported(Unreported),
    OtherProduct {
        product: String,
    },
    RequirementsUnmet {
        product: String,
        unmet: Vec<UnmetRequirement>,
    },
    UnlockStateUnreported(Unreported),
    BootloaderLocked,
    BatteryUnreported(Unreported),
    BatteryLow,
    FastbootdRefused {
        message: String,
    },
    NotInFastbootd {
        after_restart: PhoneReturn<Result<String, Unreported>>,
    },
    SlotUnreported(Unreported),
    SlotCountUnreported {
        slot: String,
        unreported: Unreported,
    },
    TooFewSlots {
        slot: String,
        slot_count: u64,
    },
    SlotOutsideCount {
        slot: String,
        slot_count: u64,
    },
    PartitionSizeUnreported(Unreported),
    PartitionsUnfit {
        unfit: Vec<UnfitPartition>,
        count: usize,
    },
    TransferSizeUnreported(Unreported),
    TransferSizeTooSmall {
        download_limit: u32,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnmetRequirement {
    pub variable: RequiredVariable,
    pub reported: Option<String>,
    pub values: Vec<RequiredValue>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnfitPartition {
    pub partition: String,
    pub image_size: u64,
    pub partition_size: u64,
}

pub type PhoneCheck<'a> = Result<&'a PassedCheck, &'a PhoneCheckFailure>;

/// Why the check refuses the phone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CheckRefusal {
    /// The phone still runs fastbootd after its restart into fastboot mode, or did not come back
    /// from that restart, so none of the checks ran.
    NotInFastbootMode,
    Failed(PhoneCheckFailure),
}

/// The fastboot that the phone runs: the one of its bootloader, or fastbootd.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PhoneMode {
    FastbootMode,
    Fastbootd,
}

impl PhoneMode {
    /// The mode that `is-userspace` reports. Bootloaders often do not know the variable, so only
    /// `yes` means fastbootd.
    fn of(is_userspace: &Result<String, Unreported>) -> Self {
        match is_userspace {
            Ok(answer) if answer.parse() == Ok(YesNo::Yes) => Self::Fastbootd,
            _ => Self::FastbootMode,
        }
    }

    /// The command that restarts the phone into this mode, as the phone receives it.
    #[must_use]
    pub fn restart_command(self) -> impl fmt::Display {
        self.restart()
    }

    fn restart(self) -> Command<'static> {
        match self {
            Self::FastbootMode => Command::RebootBootloader,
            Self::Fastbootd => Command::RebootFastboot,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum CheckReport<'a> {
    Restarting(PhoneMode),
    Checked(PhoneCheck<'a>),
}

/// How a restart of the phone ended: the phone came back, with what the check learned from it, or
/// the person reported that it did not come back.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PhoneReturn<T> {
    CameBack(T),
    DidNotComeBack,
}

pub trait CheckHost {
    type Link: Link;

    /// Opens a new link to the phone after the phone restarted, or reports that the phone did not
    /// come back.
    ///
    /// # Errors
    ///
    /// Returns a link error when the phone that came back cannot be opened.
    fn reconnect(
        &mut self,
    ) -> impl Future<Output = Result<PhoneReturn<Self::Link>, <Self::Link as Link>::Error>>;

    fn report(&mut self, report: CheckReport<'_>);
}

/// The phone that passed every check, running fastbootd, with the values of fastbootd that the
/// install needs.
pub struct CheckedPhone<L> {
    pub(crate) fastboot: Fastboot<L>,
    pub(crate) slots: PhoneSlots,
    pub(crate) download_limit: u32,
}

enum Stop<E> {
    Phone(FastbootError<E>),
    Refused(CheckRefusal),
}

impl<E> From<FastbootError<E>> for Stop<E> {
    fn from(error: FastbootError<E>) -> Self {
        Self::Phone(error)
    }
}

impl<E> From<PhoneCheckFailure> for Stop<E> {
    fn from(failure: PhoneCheckFailure) -> Self {
        Self::Refused(CheckRefusal::Failed(failure))
    }
}

/// Runs the checks that the prepared install needs on the phone and reports each result and each
/// restart to `host` as it comes. The model, bootloader and battery are checked in fastboot mode,
/// where the bootloader reports them; a phone in fastbootd is restarted into fastboot mode first.
/// Then the phone is restarted into fastbootd, which takes the writes, and the checks of its slot,
/// transfer size and partitions run there.
///
/// # Errors
///
/// Returns a [`FastbootError`] when the phone cannot be asked: the link fails, the phone that came
/// back after a restart cannot be opened, or it refuses or garbles a command. It also returns one when an
/// image split into downloads cannot be read back. A phone that the check refuses is not an error
/// of this function. The function returns that refusal as the inner `Err`. The checks after a
/// failed one do not run.
pub async fn check_phone<H: CheckHost>(
    fastboot: Fastboot<H::Link>,
    prepared: &PreparedInstall<'_>,
    host: &mut H,
) -> Result<Result<CheckedPhone<H::Link>, CheckRefusal>, FastbootError<<H::Link as Link>::Error>> {
    match run_checks(fastboot, prepared, host).await {
        Ok(phone) => Ok(Ok(phone)),
        Err(Stop::Refused(refusal)) => Ok(Err(refusal)),
        Err(Stop::Phone(error)) => Err(error),
    }
}

async fn run_checks<H: CheckHost>(
    fastboot: Fastboot<H::Link>,
    prepared: &PreparedInstall<'_>,
    host: &mut H,
) -> Result<CheckedPhone<H::Link>, Stop<<H::Link as Link>::Error>> {
    let mut fastboot = enter_fastboot_mode(fastboot, host).await?;
    record_check(host, check_model(&mut fastboot, prepared.release()).await)?;
    record_check(host, check_bootloader(&mut fastboot).await)?;
    record_check(host, check_battery(&mut fastboot).await)?;
    let fastboot = enter_fastbootd(fastboot, host).await;
    let mut fastboot = record(host, fastboot, |_| PassedCheck::Fastbootd)?;
    let slots = record(host, read_slots(&mut fastboot, prepared).await, |slots| {
        PassedCheck::Slot {
            slot: slots.current.clone(),
        }
    })?;
    let download_limit = record(
        host,
        read_download_limit(&mut fastboot).await,
        |&download_limit| PassedCheck::TransferSize { download_limit },
    )?;
    record_check(
        host,
        check_partitions(&mut fastboot, prepared, &slots, download_limit).await,
    )?;
    Ok(CheckedPhone {
        fastboot,
        slots,
        download_limit,
    })
}

/// Reports the result of one check to `host`, a pass as `passed` describes it, and hands the
/// result on.
fn record<T, E>(
    host: &mut impl CheckHost,
    check: Result<T, Stop<E>>,
    passed: impl FnOnce(&T) -> PassedCheck,
) -> Result<T, Stop<E>> {
    match &check {
        Ok(found) => host.report(CheckReport::Checked(Ok(&passed(found)))),
        Err(Stop::Refused(CheckRefusal::Failed(failure))) => {
            host.report(CheckReport::Checked(Err(failure)));
        }
        Err(Stop::Refused(CheckRefusal::NotInFastbootMode) | Stop::Phone(_)) => {}
    }
    check
}

/// Reports the result of a check that only passes or fails to `host`.
fn record_check<E>(
    host: &mut impl CheckHost,
    check: Result<PassedCheck, Stop<E>>,
) -> Result<(), Stop<E>> {
    record(host, check, PassedCheck::clone).map(drop)
}

/// The link to the phone in fastboot mode: a phone in fastbootd is restarted into fastboot mode,
/// where the bootloader reports the values of the first checks.
async fn enter_fastboot_mode<H: CheckHost>(
    mut fastboot: Fastboot<H::Link>,
    host: &mut H,
) -> Result<Fastboot<H::Link>, Stop<<H::Link as Link>::Error>> {
    if read_mode(&mut fastboot).await? == PhoneMode::FastbootMode {
        return Ok(fastboot);
    }
    let PhoneReturn::CameBack(mut fastboot) =
        restart(fastboot, host, PhoneMode::FastbootMode).await?
    else {
        return Err(Stop::Refused(CheckRefusal::NotInFastbootMode));
    };
    match read_mode(&mut fastboot).await? {
        PhoneMode::FastbootMode => Ok(fastboot),
        PhoneMode::Fastbootd => Err(Stop::Refused(CheckRefusal::NotInFastbootMode)),
    }
}

/// The link to the phone after its restart into fastbootd, checked to run fastbootd.
async fn enter_fastbootd<H: CheckHost>(
    fastboot: Fastboot<H::Link>,
    host: &mut H,
) -> Result<Fastboot<H::Link>, Stop<<H::Link as Link>::Error>> {
    let PhoneReturn::CameBack(mut fastboot) = restart(fastboot, host, PhoneMode::Fastbootd)
        .await
        .map_err(|error| match error {
        FastbootError::Failed { message, .. } => {
            PhoneCheckFailure::FastbootdRefused { message }.into()
        }
        error => Stop::Phone(error),
    })?
    else {
        return Err(PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::DidNotComeBack,
        }
        .into());
    };
    let is_userspace = fastboot.read_variable(&Variable::IsUserspace).await?;
    match PhoneMode::of(&is_userspace) {
        PhoneMode::Fastbootd => Ok(fastboot),
        PhoneMode::FastbootMode => Err(PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::CameBack(is_userspace),
        }
        .into()),
    }
}

async fn read_mode<L: Link>(
    fastboot: &mut Fastboot<L>,
) -> Result<PhoneMode, FastbootError<L::Error>> {
    Ok(PhoneMode::of(
        &fastboot.read_variable(&Variable::IsUserspace).await?,
    ))
}

/// Restarts the phone into `mode` and opens the link to the phone that comes back. The restart is
/// reported once the phone took the command, so that the person chooses the phone again only after
/// it began to restart.
async fn restart<H: CheckHost>(
    mut fastboot: Fastboot<H::Link>,
    host: &mut H,
    mode: PhoneMode,
) -> Result<PhoneReturn<Fastboot<H::Link>>, FastbootError<<H::Link as Link>::Error>> {
    fastboot.run(mode.restart()).await?;
    host.report(CheckReport::Restarting(mode));
    Ok(match host.reconnect().await.map_err(FastbootError::Link)? {
        PhoneReturn::CameBack(link) => PhoneReturn::CameBack(fastboot.reconnected(link)),
        PhoneReturn::DidNotComeBack => PhoneReturn::DidNotComeBack,
    })
}

async fn check_model<L: Link>(
    fastboot: &mut Fastboot<L>,
    release: &Release,
) -> Result<PassedCheck, Stop<L::Error>> {
    let product = fastboot
        .read_variable(&Variable::Required(RequiredVariable::Product))
        .await?
        .map_err(PhoneCheckFailure::ProductUnreported)?;
    if !release.parts().accepts_product(&product) {
        return Err(PhoneCheckFailure::OtherProduct { product }.into());
    }
    let mut unmet = Vec::new();
    for requirement in release.parts().requirements_on(&product) {
        let reported = fastboot
            .read_variable(&Variable::Required(requirement.variable.clone()))
            .await?
            .ok();
        if !reported
            .as_ref()
            .is_some_and(|value| requirement.accepts(value))
        {
            unmet.push(UnmetRequirement {
                variable: requirement.variable.clone(),
                reported,
                values: requirement.values.clone(),
            });
        }
    }
    if unmet.is_empty() {
        Ok(PassedCheck::Model { product })
    } else {
        Err(PhoneCheckFailure::RequirementsUnmet { product, unmet }.into())
    }
}

async fn check_bootloader<L: Link>(
    fastboot: &mut Fastboot<L>,
) -> Result<PassedCheck, Stop<L::Error>> {
    match fastboot
        .read_answer(&Variable::Unlocked)
        .await?
        .map_err(PhoneCheckFailure::UnlockStateUnreported)?
    {
        YesNo::Yes => Ok(PassedCheck::Bootloader),
        YesNo::No => Err(PhoneCheckFailure::BootloaderLocked.into()),
    }
}

async fn check_battery<L: Link>(fastboot: &mut Fastboot<L>) -> Result<PassedCheck, Stop<L::Error>> {
    match fastboot
        .read_answer(&Variable::BatterySocOk)
        .await?
        .map_err(PhoneCheckFailure::BatteryUnreported)?
    {
        YesNo::Yes => Ok(PassedCheck::Battery),
        YesNo::No => Err(PhoneCheckFailure::BatteryLow.into()),
    }
}

async fn read_slots<L: Link>(
    fastboot: &mut Fastboot<L>,
    prepared: &PreparedInstall<'_>,
) -> Result<PhoneSlots, Stop<L::Error>> {
    let reported = fastboot
        .read_variable(&Variable::CurrentSlot)
        .await?
        .map_err(PhoneCheckFailure::SlotUnreported)?;
    let current = reported.trim_start_matches('_').to_owned();
    let other = if prepared.flashes_other_slot() {
        Some(read_other_slot(fastboot, &current).await?)
    } else {
        None
    };
    Ok(PhoneSlots { current, other })
}

async fn read_other_slot<L: Link>(
    fastboot: &mut Fastboot<L>,
    current: &str,
) -> Result<String, Stop<L::Error>> {
    let slot_count = fastboot
        .read_size(&Variable::SlotCount)
        .await?
        .map_err(|unreported| PhoneCheckFailure::SlotCountUnreported {
            slot: current.to_owned(),
            unreported,
        })?;
    if slot_count < 2 {
        return Err(PhoneCheckFailure::TooFewSlots {
            slot: current.to_owned(),
            slot_count,
        }
        .into());
    }
    other_slot(current, slot_count).ok_or_else(|| {
        PhoneCheckFailure::SlotOutsideCount {
            slot: current.to_owned(),
            slot_count,
        }
        .into()
    })
}

async fn check_partitions<L: Link>(
    fastboot: &mut Fastboot<L>,
    prepared: &PreparedInstall<'_>,
    slots: &PhoneSlots,
    download_limit: u32,
) -> Result<PassedCheck, Stop<L::Error>> {
    let count = prepared.physical_images().count();
    let mut unfit = Vec::new();
    for (partition, slot, image) in prepared.physical_images() {
        let target = flash_target(prepared.release(), partition, slot, slots)?;
        let partition_size = fastboot
            .read_size(&Variable::PartitionSize(target.clone()))
            .await?
            .map_err(PhoneCheckFailure::PartitionSizeUnreported)?;
        let image_size = image
            .plan(download_limit)
            .map_err(FastbootError::Split)?
            .ok_or(PhoneCheckFailure::TransferSizeTooSmall { download_limit })?
            .written_len();
        if image_size > partition_size {
            unfit.push(UnfitPartition {
                partition: target,
                image_size,
                partition_size,
            });
        }
    }
    if unfit.is_empty() {
        Ok(PassedCheck::Partitions { count })
    } else {
        Err(PhoneCheckFailure::PartitionsUnfit { unfit, count }.into())
    }
}

async fn read_download_limit<L: Link>(fastboot: &mut Fastboot<L>) -> Result<u32, Stop<L::Error>> {
    let max_download_size = fastboot
        .read_size(&Variable::MaxDownloadSize)
        .await?
        .map_err(PhoneCheckFailure::TransferSizeUnreported)?;
    let download_limit = download_limit(max_download_size);
    if u64::from(download_limit) >= min_split_len(BLOCK_LEN) {
        Ok(download_limit)
    } else {
        Err(PhoneCheckFailure::TransferSizeTooSmall { download_limit }.into())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::io;
    use std::pin::pin;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use byte_io::{ByteSource, MemorySource, SourceError};
    use release::{
        Base64Bytes, FlashSlot, FormatVersion, Package, PartitionName, Requirement, Step,
        UncompressedPayload, WrittenImage,
    };

    use super::*;
    use crate::test_images::{blocks_len, sparse_image};
    use crate::{InstallSteps, ReleaseFiles};

    const DIGEST: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    /// The reply of the phone to each command, in each mode, by the text of the command.
    #[derive(Clone)]
    struct Replies {
        fastboot_mode: HashMap<&'static str, String>,
        fastbootd: HashMap<&'static str, String>,
    }

    impl Replies {
        fn of(&self, mode: PhoneMode) -> &HashMap<&'static str, String> {
            match mode {
                PhoneMode::FastbootMode => &self.fastboot_mode,
                PhoneMode::Fastbootd => &self.fastbootd,
            }
        }
    }

    struct FakePhone {
        replies: Replies,
        sent: RefCell<Vec<(PhoneMode, String)>>,
        restarting_into: Cell<Option<PhoneMode>>,
    }

    struct FakeLink {
        phone: Rc<FakePhone>,
        mode: PhoneMode,
        reply: Vec<u8>,
    }

    impl Link for FakeLink {
        type Error = io::Error;

        // The fake phone takes commands only, and a fastboot command is at most FB_COMMAND_SZ bytes
        // (system/core/fastboot/constants.h of android-17.0.0_r1, checked 2026-11-18).
        const SEND_LIMIT: usize = 4096;

        async fn send(&mut self, bytes: &[u8]) -> Result<(), io::Error> {
            let command = String::from_utf8(bytes.to_vec()).unwrap();
            self.reply = self
                .phone
                .replies
                .of(self.mode)
                .get(command.as_str())
                .map_or("FAILunknown variable", String::as_str)
                .as_bytes()
                .to_vec();
            match command.as_str() {
                "reboot-bootloader" => self
                    .phone
                    .restarting_into
                    .set(Some(PhoneMode::FastbootMode)),
                "reboot-fastboot" => self.phone.restarting_into.set(Some(PhoneMode::Fastbootd)),
                _ => {}
            }
            self.phone.sent.borrow_mut().push((self.mode, command));
            Ok(())
        }

        async fn receive(&mut self, _limit: u32) -> Result<Vec<u8>, io::Error> {
            Ok(std::mem::take(&mut self.reply))
        }
    }

    #[derive(Debug, Eq, PartialEq)]
    enum Report {
        Restarting(PhoneMode),
        Checked(Result<PassedCheck, PhoneCheckFailure>),
    }

    /// How the wait for the phone ends after a restart.
    #[derive(Clone, Copy)]
    enum AfterRestart {
        ComesBack,
        CannotBeOpened,
        DoesNotComeBack,
    }

    struct Host {
        phone: Rc<FakePhone>,
        after_restart: AfterRestart,
        reports: Vec<Report>,
    }

    impl CheckHost for Host {
        type Link = FakeLink;

        async fn reconnect(&mut self) -> Result<PhoneReturn<FakeLink>, io::Error> {
            match self.after_restart {
                AfterRestart::CannotBeOpened => Err(io::ErrorKind::NotFound.into()),
                AfterRestart::DoesNotComeBack => Ok(PhoneReturn::DidNotComeBack),
                AfterRestart::ComesBack => {
                    let mode = self
                        .phone
                        .restarting_into
                        .take()
                        .expect("the phone comes back only after a reboot command");
                    Ok(PhoneReturn::CameBack(FakeLink {
                        phone: Rc::clone(&self.phone),
                        mode,
                        reply: Vec::new(),
                    }))
                }
            }
        }

        fn report(&mut self, report: CheckReport<'_>) {
            self.reports.push(match report {
                CheckReport::Restarting(mode) => Report::Restarting(mode),
                CheckReport::Checked(check) => {
                    Report::Checked(check.cloned().map_err(Clone::clone))
                }
            });
        }
    }

    struct StoredImages<'a>(&'a HashMap<&'a str, Vec<u8>>);

    impl ReleaseFiles for StoredImages<'_> {
        fn image(&self, partition: &PartitionName) -> Result<Rc<dyn ByteSource>, SourceError> {
            Ok(Rc::new(MemorySource::new(
                self.0[partition.as_str()].clone(),
            )))
        }

        fn super_empty(&self) -> Result<Rc<dyn ByteSource>, SourceError> {
            panic!("the release has no update-super step")
        }
    }

    /// The values of fastbootd that the check hands to the install.
    #[derive(Debug, Eq, PartialEq)]
    struct Checked {
        slot: String,
        other_slot: Option<String>,
        download_limit: u32,
    }

    struct Run {
        result: Result<Result<Checked, CheckRefusal>, FastbootError<io::Error>>,
        reports: Vec<Report>,
        sent: Vec<(PhoneMode, String)>,
    }

    impl Run {
        fn checked(&self) -> &Checked {
            match &self.result {
                Ok(Ok(checked)) => checked,
                other => panic!("the phone passes the check, not {other:?}"),
            }
        }

        fn refusal(&self) -> &CheckRefusal {
            match &self.result {
                Ok(Err(refusal)) => refusal,
                other => panic!("the check refuses the phone, not {other:?}"),
            }
        }

        fn failure(&self) -> &PhoneCheckFailure {
            match self.refusal() {
                CheckRefusal::Failed(failure) => failure,
                refusal @ CheckRefusal::NotInFastbootMode => {
                    panic!("the phone fails a check, not {refusal:?}")
                }
            }
        }

        fn error(&self) -> &FastbootError<io::Error> {
            match &self.result {
                Err(error) => error,
                other => panic!("the check stops with an error, not {other:?}"),
            }
        }
    }

    fn sent_in(sent: &[(PhoneMode, String)], mode: PhoneMode) -> Vec<&str> {
        sent.iter()
            .filter(|(sent_in, _)| *sent_in == mode)
            .map(|(_, command)| command.as_str())
            .collect()
    }

    fn release() -> Release {
        let images = format!(
            r#"{{"boot": {{"kind": "shipped", "sha256": "{DIGEST}", "size": 100}},
                "dtbo": {{"kind": "shipped", "sha256": "{DIGEST}", "size": 50}},
                "modem": {{"kind": "shipped", "sha256": "{DIGEST}", "size": 30}}}}"#
        );
        Release::from_json(&format!(
            r#"{{
                "format": 1,
                "device": "spacewar",
                "build": "build",
                "requirements": [
                    {{"variable": "product", "values": ["Spacewar"]}},
                    {{"variable": "version-baseband", "values": ["1.0"]}}
                ],
                "sources": [],
                "images": {images},
                "install": [
                    {{"step": "flash", "partition": "boot", "logical": false}},
                    {{"step": "flash", "partition": "dtbo", "logical": false}},
                    {{"step": "flash", "partition": "modem", "logical": false}},
                    {{"step": "flash", "partition": "modem", "logical": false, "slot": "other"}}
                ],
                "package": {{
                    "facts": {{
                        "build": {{
                            "device": "Spacewar",
                            "fingerprint": "fingerprint",
                            "incremental": "1",
                            "sdk_level": 37,
                            "security_patch_level": "2026-11-01",
                            "timestamp": 1
                        }},
                        "ota_certificate": "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n"
                    }},
                    "partitions": {{"boot": [], "modem": []}},
                    "payload_crc32": 0,
                    "signatures": {{"metadata": "AA==", "payload": "AA==", "whole_file": "AA=="}},
                    "sha256": "{DIGEST}",
                    "size": 1
                }}
            }}"#
        ))
        .unwrap()
    }

    fn ready_phone() -> Replies {
        let replies = |pairs: &[(&'static str, &str)]| {
            pairs
                .iter()
                .map(|(command, reply)| (*command, (*reply).to_owned()))
                .collect()
        };
        Replies {
            fastboot_mode: replies(&[
                ("getvar:product", "OKAYSpacewar"),
                ("getvar:version-baseband", "OKAY1.0"),
                ("getvar:unlocked", "OKAYyes"),
                ("getvar:battery-soc-ok", "OKAYyes"),
                ("reboot-fastboot", "OKAY"),
            ]),
            fastbootd: replies(&[
                ("getvar:is-userspace", "OKAYyes"),
                ("getvar:current-slot", "OKAY_a"),
                ("getvar:slot-count", "OKAY2"),
                ("getvar:partition-size:boot_a", "OKAY0x100"),
                ("getvar:partition-size:dtbo", "OKAY50"),
                ("getvar:partition-size:modem_a", "OKAY30"),
                ("getvar:partition-size:modem_b", "OKAY30"),
                ("getvar:max-download-size", "OKAY0x10000000"),
                ("reboot-bootloader", "OKAY"),
            ]),
        }
    }

    fn raw_images() -> HashMap<&'static str, Vec<u8>> {
        HashMap::from([
            ("boot", vec![1; 100]),
            ("dtbo", vec![1; 50]),
            ("modem", vec![1; 30]),
        ])
    }

    fn check(replies: &Replies) -> Run {
        check_from(PhoneMode::FastbootMode, replies, &raw_images())
    }

    fn check_from(mode: PhoneMode, replies: &Replies, images: &HashMap<&str, Vec<u8>>) -> Run {
        check_with(mode, &release(), replies, images, AfterRestart::ComesBack)
    }

    /// The release of [`release`] without its step that flashes the other slot.
    fn release_for_the_current_slot() -> Release {
        let mut parts = release().parts().clone();
        parts.install.retain(|step| {
            !matches!(
                step,
                Step::Flash {
                    slot: FlashSlot::Other,
                    ..
                }
            )
        });
        Release::new(parts).unwrap()
    }

    /// The release of [`release`] with `requirements` in place of its own, in format 4, the first
    /// format that lists requirements limited to one product.
    fn release_requiring(requirements: Vec<Requirement>) -> Release {
        let mut parts = release().parts().clone();
        parts.format = FormatVersion::V4;
        parts.requirements = requirements;
        parts.package.uncompressed_payload = Some(uncompressed_payload(&parts.package));
        Release::new(parts).unwrap()
    }

    fn uncompressed_payload(package: &Package) -> UncompressedPayload {
        let signatures = Base64Bytes::from(package.signatures.payload.clone());
        let signatures_len = u64::try_from(signatures.as_bytes().len()).unwrap();
        let metadata_size = 10;
        let boot_and_modem_size = 100 + 30;
        UncompressedPayload {
            metadata_file: WrittenImage {
                sha256: package.sha256,
                size: metadata_size + signatures_len,
            },
            metadata_size,
            signatures,
            sha256: package.sha256,
            size: metadata_size + signatures_len + boot_and_modem_size + signatures_len,
        }
    }

    fn requirement(for_product: Option<&str>, variable: &str, values: &[&str]) -> Requirement {
        Requirement {
            for_product: for_product.map(|product| product.parse().unwrap()),
            variable: variable.parse().unwrap(),
            values: values.iter().map(|value| value.parse().unwrap()).collect(),
        }
    }

    fn guacamole_release() -> Release {
        release_requiring(vec![
            requirement(None, "product", &["msmnile", "OnePlus7Pro"]),
            requirement(Some("msmnile"), "has-slot:system", &["yes"]),
            requirement(Some("msmnile"), "variant", &["SDM UFS"]),
            requirement(Some("msmnile"), "partition-type:op2", &["raw"]),
        ])
    }

    /// [`ready_phone`] with the values that `fastboot getvar all` reports in fastboot mode on the
    /// phone of [`guacamole_release`] for the variables that the release requires.
    fn oneplus_7_pro() -> Replies {
        let mut replies = ready_phone();
        replies.fastboot_mode.extend(
            [
                ("getvar:product", "OKAYmsmnile"),
                ("getvar:has-slot:system", "OKAYyes"),
                ("getvar:variant", "OKAYSDM UFS"),
                ("getvar:partition-type:op2", "OKAYraw"),
            ]
            .map(|(command, reply)| (command, reply.to_owned())),
        );
        replies
    }

    /// The check of `release` on a phone in fastboot mode with `replies`.
    fn check_release(release: &Release, replies: &Replies) -> Run {
        check_with(
            PhoneMode::FastbootMode,
            release,
            replies,
            &raw_images(),
            AfterRestart::ComesBack,
        )
    }

    fn check_with(
        mode: PhoneMode,
        release: &Release,
        replies: &Replies,
        images: &HashMap<&str, Vec<u8>>,
        after_restart: AfterRestart,
    ) -> Run {
        let phone = Rc::new(FakePhone {
            replies: replies.clone(),
            sent: RefCell::new(Vec::new()),
            restarting_into: Cell::new(None),
        });
        let link = FakeLink {
            phone: Rc::clone(&phone),
            mode,
            reply: Vec::new(),
        };
        let fastboot = Fastboot::new(link, Box::new(|_message| {}));
        let prepared =
            PreparedInstall::read(InstallSteps::of(release).unwrap(), &StoredImages(images))
                .unwrap();
        let mut host = Host {
            phone: Rc::clone(&phone),
            after_restart,
            reports: Vec::new(),
        };
        let result = {
            let future = pin!(check_phone(fastboot, &prepared, &mut host));
            let Poll::Ready(result) = future.poll(&mut Context::from_waker(Waker::noop())) else {
                panic!("the fake phone returns every reply at once");
            };
            result.map(|checked| {
                checked.map(|phone| Checked {
                    slot: phone.slots.current,
                    other_slot: phone.slots.other,
                    download_limit: phone.download_limit,
                })
            })
        };
        Run {
            result,
            reports: host.reports,
            sent: phone.sent.take(),
        }
    }

    fn unreported(variable: Variable, refusal: Option<&str>) -> Unreported {
        Unreported {
            variable,
            refusal: refusal.map(str::to_owned),
        }
    }

    fn passed(check: PassedCheck) -> Report {
        Report::Checked(Ok(check))
    }

    fn failed(failure: &PhoneCheckFailure) -> Report {
        Report::Checked(Err(failure.clone()))
    }

    #[test]
    fn a_phone_in_fastboot_mode_passes_the_bootloader_checks_then_the_fastbootd_checks() {
        let run = check(&ready_phone());
        assert_eq!(
            run.checked(),
            &Checked {
                slot: "a".to_owned(),
                other_slot: Some("b".to_owned()),
                download_limit: 0x1000_0000
            }
        );
        assert_eq!(
            run.reports,
            [
                passed(PassedCheck::Model {
                    product: "Spacewar".to_owned()
                }),
                passed(PassedCheck::Bootloader),
                passed(PassedCheck::Battery),
                Report::Restarting(PhoneMode::Fastbootd),
                passed(PassedCheck::Fastbootd),
                passed(PassedCheck::Slot {
                    slot: "a".to_owned()
                }),
                passed(PassedCheck::TransferSize {
                    download_limit: 0x1000_0000
                }),
                passed(PassedCheck::Partitions { count: 4 }),
            ]
        );
    }

    #[test]
    fn the_check_reads_only_variables_and_restarts_once_into_fastbootd() {
        let run = check(&ready_phone());
        let fastboot_mode = sent_in(&run.sent, PhoneMode::FastbootMode);
        assert_eq!(fastboot_mode.last(), Some(&"reboot-fastboot"));
        assert!(
            fastboot_mode[..fastboot_mode.len() - 1]
                .iter()
                .all(|command| command.starts_with("getvar:"))
        );
        assert!(
            sent_in(&run.sent, PhoneMode::Fastbootd)
                .iter()
                .all(|command| command.starts_with("getvar:"))
        );
        assert_eq!(
            run.sent
                .iter()
                .position(|(mode, _)| *mode == PhoneMode::Fastbootd),
            Some(fastboot_mode.len())
        );
    }

    #[test]
    fn the_baseband_is_read_in_fastboot_mode_and_the_transfer_size_in_fastbootd() {
        let run = check(&ready_phone());
        let baseband = "getvar:version-baseband";
        let transfer_size = "getvar:max-download-size";
        assert!(sent_in(&run.sent, PhoneMode::FastbootMode).contains(&baseband));
        assert!(!sent_in(&run.sent, PhoneMode::Fastbootd).contains(&baseband));
        assert!(sent_in(&run.sent, PhoneMode::Fastbootd).contains(&transfer_size));
        assert!(!sent_in(&run.sent, PhoneMode::FastbootMode).contains(&transfer_size));
    }

    #[test]
    fn a_phone_in_fastboot_mode_that_reports_no_userspace_is_checked_there() {
        let mut replies = ready_phone();
        let _no = replies
            .fastboot_mode
            .insert("getvar:is-userspace", "OKAYno".to_owned());
        let run = check(&replies);
        let _checked = run.checked();
        assert_eq!(
            run.reports[0],
            passed(PassedCheck::Model {
                product: "Spacewar".to_owned()
            })
        );
    }

    #[test]
    fn a_phone_in_fastbootd_restarts_into_fastboot_mode_before_its_first_check() {
        let run = check_from(PhoneMode::Fastbootd, &ready_phone(), &raw_images());
        let _checked = run.checked();
        assert_eq!(
            run.sent[..3],
            [
                (PhoneMode::Fastbootd, "getvar:is-userspace".to_owned()),
                (PhoneMode::Fastbootd, "reboot-bootloader".to_owned()),
                (PhoneMode::FastbootMode, "getvar:is-userspace".to_owned()),
            ]
        );
        assert_eq!(run.reports[0], Report::Restarting(PhoneMode::FastbootMode));
    }

    #[test]
    fn a_phone_still_in_fastbootd_after_the_restart_into_fastboot_mode_stops_before_the_checks() {
        let mut replies = ready_phone();
        let _yes = replies
            .fastboot_mode
            .insert("getvar:is-userspace", "OKAYyes".to_owned());
        let run = check_from(PhoneMode::Fastbootd, &replies, &raw_images());
        assert_eq!(run.refusal(), &CheckRefusal::NotInFastbootMode);
        assert_eq!(run.reports, [Report::Restarting(PhoneMode::FastbootMode)]);
        assert_eq!(
            sent_in(&run.sent, PhoneMode::FastbootMode),
            ["getvar:is-userspace"]
        );
    }

    #[test]
    fn a_refused_restart_into_fastbootd_stops_with_the_message_of_the_phone() {
        let mut replies = ready_phone();
        let _okay = replies
            .fastboot_mode
            .insert("reboot-fastboot", "FAILnot supported".to_owned());
        let run = check(&replies);
        let failure = PhoneCheckFailure::FastbootdRefused {
            message: "not supported".to_owned(),
        };
        assert_eq!(run.failure(), &failure);
        assert_eq!(run.reports[3..], [failed(&failure)]);
        assert!(sent_in(&run.sent, PhoneMode::Fastbootd).is_empty());
    }

    #[test]
    fn a_phone_that_comes_back_without_fastbootd_stops_with_the_value_it_reported() {
        let mut replies = ready_phone();
        let _yes = replies
            .fastbootd
            .insert("getvar:is-userspace", "OKAYno".to_owned());
        let run = check(&replies);
        let failure = PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::CameBack(Ok("no".to_owned())),
        };
        assert_eq!(run.failure(), &failure);
        assert_eq!(run.reports.last(), Some(&failed(&failure)));
        assert_eq!(
            sent_in(&run.sent, PhoneMode::Fastbootd),
            ["getvar:is-userspace"]
        );
    }

    #[test]
    fn a_phone_that_comes_back_without_is_userspace_stops_with_the_refusal_of_the_phone() {
        let mut replies = ready_phone();
        let _yes = replies.fastbootd.remove("getvar:is-userspace");
        let run = check(&replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::NotInFastbootd {
                after_restart: PhoneReturn::CameBack(Err(unreported(
                    Variable::IsUserspace,
                    Some("unknown variable")
                ))),
            }
        );
    }

    #[test]
    fn a_phone_that_did_not_come_back_in_fastbootd_fails_the_check_of_fastbootd() {
        let run = check_with(
            PhoneMode::FastbootMode,
            &release(),
            &ready_phone(),
            &raw_images(),
            AfterRestart::DoesNotComeBack,
        );
        let failure = PhoneCheckFailure::NotInFastbootd {
            after_restart: PhoneReturn::DidNotComeBack,
        };
        assert_eq!(run.failure(), &failure);
        assert_eq!(
            run.reports[3..],
            [Report::Restarting(PhoneMode::Fastbootd), failed(&failure)]
        );
        assert!(sent_in(&run.sent, PhoneMode::Fastbootd).is_empty());
    }

    #[test]
    fn a_phone_that_did_not_come_back_in_fastboot_mode_stops_before_the_checks() {
        let run = check_with(
            PhoneMode::Fastbootd,
            &release(),
            &ready_phone(),
            &raw_images(),
            AfterRestart::DoesNotComeBack,
        );
        assert_eq!(run.refusal(), &CheckRefusal::NotInFastbootMode);
        assert_eq!(run.reports, [Report::Restarting(PhoneMode::FastbootMode)]);
        assert!(sent_in(&run.sent, PhoneMode::FastbootMode).is_empty());
    }

    #[test]
    fn a_locked_bootloader_stops_before_the_next_variable_is_read() {
        let mut replies = ready_phone();
        let _yes = replies
            .fastboot_mode
            .insert("getvar:unlocked", "OKAYno".to_owned());
        let run = check(&replies);
        assert_eq!(run.failure(), &PhoneCheckFailure::BootloaderLocked);
        assert_eq!(
            run.sent.last(),
            Some(&(PhoneMode::FastbootMode, "getvar:unlocked".to_owned()))
        );
        assert_eq!(
            run.reports.last(),
            Some(&failed(&PhoneCheckFailure::BootloaderLocked))
        );
    }

    #[test]
    fn an_unreported_battery_state_stops_with_the_refusal_of_the_phone() {
        let mut replies = ready_phone();
        let _yes = replies.fastboot_mode.remove("getvar:battery-soc-ok");
        let run = check(&replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::BatteryUnreported(unreported(
                Variable::BatterySocOk,
                Some("unknown variable")
            ))
        );
    }

    #[test]
    fn an_empty_current_slot_stops() {
        let mut replies = ready_phone();
        let _slot = replies
            .fastbootd
            .insert("getvar:current-slot", "OKAY".to_owned());
        let run = check(&replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::SlotUnreported(unreported(Variable::CurrentSlot, None))
        );
    }

    #[test]
    fn a_phone_on_its_last_slot_has_the_first_slot_as_its_other_slot() {
        let mut replies = ready_phone();
        let _slot = replies
            .fastbootd
            .insert("getvar:current-slot", "OKAY_b".to_owned());
        let _boot = replies
            .fastbootd
            .insert("getvar:partition-size:boot_b", "OKAY0x100".to_owned());
        let run = check(&replies);
        let checked = run.checked();
        assert_eq!(
            (checked.slot.as_str(), checked.other_slot.as_deref()),
            ("b", Some("a"))
        );
    }

    #[test]
    fn a_release_for_the_current_slot_reads_no_slot_count() {
        let mut replies = ready_phone();
        let _count = replies
            .fastbootd
            .insert("getvar:slot-count", "OKAY1".to_owned());
        let run = check_with(
            PhoneMode::FastbootMode,
            &release_for_the_current_slot(),
            &replies,
            &raw_images(),
            AfterRestart::ComesBack,
        );
        assert_eq!(run.checked().other_slot, None);
        assert!(
            !run.sent
                .iter()
                .any(|(_, command)| command == "getvar:slot-count")
        );
    }

    #[test]
    fn an_unreported_slot_count_stops_with_the_current_slot() {
        let mut replies = ready_phone();
        let _count = replies.fastbootd.remove("getvar:slot-count");
        let run = check(&replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::SlotCountUnreported {
                slot: "a".to_owned(),
                unreported: unreported(Variable::SlotCount, Some("unknown variable")),
            }
        );
    }

    #[test]
    fn a_phone_with_one_slot_stops_before_the_partitions_are_read() {
        let mut replies = ready_phone();
        let _count = replies
            .fastbootd
            .insert("getvar:slot-count", "OKAY1".to_owned());
        let run = check(&replies);
        let failure = PhoneCheckFailure::TooFewSlots {
            slot: "a".to_owned(),
            slot_count: 1,
        };
        assert_eq!(*run.failure(), failure);
        assert_eq!(
            run.sent.last(),
            Some(&(PhoneMode::Fastbootd, "getvar:slot-count".to_owned()))
        );
        assert_eq!(run.reports.last(), Some(&failed(&failure)));
    }

    #[test]
    fn a_current_slot_outside_the_slot_count_stops_before_the_partitions_are_read() {
        let mut replies = ready_phone();
        let _slot = replies
            .fastbootd
            .insert("getvar:current-slot", "OKAY_c".to_owned());
        let run = check(&replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::SlotOutsideCount {
                slot: "c".to_owned(),
                slot_count: 2,
            }
        );
        assert_eq!(
            run.sent.last(),
            Some(&(PhoneMode::Fastbootd, "getvar:slot-count".to_owned()))
        );
    }

    #[test]
    fn an_other_slot_smaller_than_its_image_stops_and_is_named_alone() {
        let mut replies = ready_phone();
        let _size = replies
            .fastbootd
            .insert("getvar:partition-size:modem_b", "OKAY20".to_owned());
        let run = check(&replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::PartitionsUnfit {
                unfit: vec![UnfitPartition {
                    partition: "modem_b".to_owned(),
                    image_size: 30,
                    partition_size: 20,
                }],
                count: 4,
            }
        );
    }

    #[test]
    fn a_partition_smaller_than_its_image_stops_and_is_named_alone() {
        let mut replies = ready_phone();
        let _size = replies
            .fastbootd
            .insert("getvar:partition-size:boot_a", "OKAY0x10".to_owned());
        let run = check(&replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::PartitionsUnfit {
                unfit: vec![UnfitPartition {
                    partition: "boot_a".to_owned(),
                    image_size: 100,
                    partition_size: 0x10,
                }],
                count: 4,
            }
        );
    }

    #[test]
    fn a_raw_image_split_for_a_short_download_writes_whole_blocks_past_an_unaligned_partition() {
        let boot_len = blocks_len(2) + 100;
        let mut replies = ready_phone();
        let _size = replies
            .fastbootd
            .insert("getvar:partition-size:boot_a", format!("OKAY{boot_len:#x}"));
        let _limit = replies.fastbootd.insert(
            "getvar:max-download-size",
            format!("OKAY{:#x}", min_split_len(BLOCK_LEN)),
        );
        let mut images = raw_images();
        let _boot = images.insert("boot", vec![1; usize::try_from(boot_len).unwrap()]);
        let run = check_from(PhoneMode::FastbootMode, &replies, &images);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::PartitionsUnfit {
                unfit: vec![UnfitPartition {
                    partition: "boot_a".to_owned(),
                    image_size: blocks_len(3),
                    partition_size: boot_len,
                }],
                count: 4,
            }
        );
    }

    #[test]
    fn a_sparse_image_whose_blocks_outgrow_the_partition_stops_though_its_file_fits() {
        let mut replies = ready_phone();
        let _size = replies.fastbootd.insert(
            "getvar:partition-size:boot_a",
            format!("OKAY{:#x}", blocks_len(2)),
        );
        let mut images = raw_images();
        let boot = sparse_image(1, 2);
        assert!(u64::try_from(boot.len()).unwrap() < blocks_len(2));
        let _raw = images.insert("boot", boot);
        let run = check_from(PhoneMode::FastbootMode, &replies, &images);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::PartitionsUnfit {
                unfit: vec![UnfitPartition {
                    partition: "boot_a".to_owned(),
                    image_size: blocks_len(3),
                    partition_size: blocks_len(2),
                }],
                count: 4,
            }
        );
    }

    #[test]
    fn an_unreported_partition_size_stops_with_the_refusal_of_the_phone() {
        let mut replies = ready_phone();
        let _size = replies.fastbootd.remove("getvar:partition-size:boot_a");
        let run = check(&replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::PartitionSizeUnreported(unreported(
                Variable::PartitionSize("boot_a".to_owned()),
                Some("unknown variable")
            ))
        );
        assert_eq!(
            run.sent.last(),
            Some(&(
                PhoneMode::Fastbootd,
                "getvar:partition-size:boot_a".to_owned()
            ))
        );
    }

    #[test]
    fn another_product_stops_before_the_other_requirements_are_read() {
        let mut replies = ready_phone();
        let _product = replies
            .fastboot_mode
            .insert("getvar:product", "OKAYOther".to_owned());
        let _baseband = replies
            .fastboot_mode
            .insert("getvar:version-baseband", "OKAY2.0".to_owned());
        let run = check(&replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::OtherProduct {
                product: "Other".to_owned()
            }
        );
        assert_eq!(
            sent_in(&run.sent, PhoneMode::FastbootMode),
            ["getvar:is-userspace", "getvar:product"]
        );
    }

    #[test]
    fn a_refused_restart_into_fastboot_mode_stops_the_check_with_an_error_and_no_row() {
        let mut replies = ready_phone();
        let _okay = replies
            .fastbootd
            .insert("reboot-bootloader", "FAILnot allowed".to_owned());
        let run = check_from(PhoneMode::Fastbootd, &replies, &raw_images());
        assert!(matches!(
            run.error(),
            FastbootError::Failed { command, message }
                if command == "reboot-bootloader" && message == "not allowed"
        ));
        assert_eq!(run.reports, []);
    }

    #[test]
    fn a_phone_that_cannot_be_opened_after_the_restart_stops_the_check_with_a_link_error() {
        let run = check_with(
            PhoneMode::FastbootMode,
            &release(),
            &ready_phone(),
            &raw_images(),
            AfterRestart::CannotBeOpened,
        );
        assert!(matches!(run.error(), FastbootError::Link(_)));
        assert_eq!(
            run.reports.last(),
            Some(&Report::Restarting(PhoneMode::Fastbootd))
        );
    }

    #[test]
    fn an_unexpected_reply_to_the_restart_into_fastbootd_is_an_error_and_no_refusal() {
        let mut replies = ready_phone();
        let _okay = replies
            .fastboot_mode
            .insert("reboot-fastboot", "BUSYwait".to_owned());
        let run = check(&replies);
        assert!(matches!(
            run.error(),
            FastbootError::UnexpectedReply { command, .. } if command == "reboot-fastboot"
        ));
        assert_eq!(run.reports.len(), 3);
        assert!(
            run.reports
                .iter()
                .all(|report| matches!(report, Report::Checked(Ok(_))))
        );
    }

    #[test]
    fn a_oneplus_7_pro_meets_every_requirement_for_its_product() {
        let run = check_release(&guacamole_release(), &oneplus_7_pro());
        let _checked = run.checked();
        assert_eq!(
            run.reports.first(),
            Some(&passed(PassedCheck::Model {
                product: "msmnile".to_owned()
            }))
        );
        assert_eq!(
            sent_in(&run.sent, PhoneMode::FastbootMode)[..5],
            [
                "getvar:is-userspace",
                "getvar:product",
                "getvar:has-slot:system",
                "getvar:variant",
                "getvar:partition-type:op2",
            ]
        );
    }

    #[test]
    fn a_phone_of_the_same_product_without_the_partition_type_stops_on_that_requirement() {
        let mut replies = oneplus_7_pro();
        let _op2 = replies.fastboot_mode.remove("getvar:partition-type:op2");
        let run = check_release(&guacamole_release(), &replies);
        assert_eq!(
            *run.failure(),
            PhoneCheckFailure::RequirementsUnmet {
                product: "msmnile".to_owned(),
                unmet: vec![UnmetRequirement {
                    variable: RequiredVariable::PartitionType("op2".parse().unwrap()),
                    reported: None,
                    values: vec![RequiredValue::Exact("raw".to_owned())],
                }],
            }
        );
    }

    #[test]
    fn a_requirement_limited_to_another_product_is_never_asked() {
        let release = release_requiring(vec![
            requirement(None, "product", &["Spacewar"]),
            requirement(Some("msmnile"), "variant", &["SDM UFS"]),
        ]);
        let run = check_release(&release, &ready_phone());
        let _checked = run.checked();
        assert!(
            !run.sent
                .iter()
                .any(|(_, command)| command == "getvar:variant")
        );
    }
}
