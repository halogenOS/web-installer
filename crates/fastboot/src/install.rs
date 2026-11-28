// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use bulk_link::Link;
use byte_io::{ByteSource, SourceError};
use release::{FlashSlot, PartitionName, Release};
use sparse_image::SparseImageError;

use crate::checked_image::CheckedImage;
use crate::flash_plan::{InstallStep, InstallSteps, PhoneSlots, flash_target};
use crate::protocol::Command;
use crate::{CheckedPhone, FastbootError, PrepareError, Variable};

const NO_SNAPSHOT_UPDATE: &str = "none";

/// The files of a release that the install writes to the phone.
pub trait ReleaseFiles {
    /// The image that the install flashes to `partition`.
    ///
    /// # Errors
    ///
    /// Returns the [`SourceError`] that stops the image from being opened.
    fn image(&self, partition: &PartitionName) -> Result<Rc<dyn ByteSource>, SourceError>;

    /// The image of an empty super partition.
    ///
    /// # Errors
    ///
    /// Returns the [`SourceError`] that stops the image from being opened.
    fn super_empty(&self) -> Result<Rc<dyn ByteSource>, SourceError>;
}

#[derive(Clone, Copy, Debug)]
pub enum InstallProgress<'a> {
    Step {
        index: usize,
        count: usize,
        step: InstallStep<'a>,
    },
    Sent {
        sent: u64,
        total: u64,
    },
}

/// How an install ends after it wrote every image.
#[derive(Debug)]
pub enum InstallEnd<E> {
    InRecovery,
    /// The reboot into the recovery, which the install sends to fastbootd, failed or went
    /// unanswered.
    RebootUnconfirmed(FastbootError<E>),
}

/// The steps of the install of a release, with the image that each flash step writes already
/// read and checked.
pub struct PreparedInstall<'r> {
    release: &'r Release,
    steps: Vec<(InstallStep<'r>, PreparedStep<'r>)>,
}

enum PreparedStep<'r> {
    Flash {
        partition: &'r PartitionName,
        logical: bool,
        slot: &'r FlashSlot,
        image: CheckedImage,
    },
    UpdateSuper {
        super_device: &'r PartitionName,
        layout: Rc<dyn ByteSource>,
    },
}

impl<'r> PreparedStep<'r> {
    /// The step with the file that it writes opened, and an image checked.
    fn read(step: InstallStep<'r>, files: &impl ReleaseFiles) -> Result<Self, PrepareError> {
        Ok(match step {
            InstallStep::Flash {
                partition,
                logical,
                slot,
            } => {
                let image = files.image(partition).map_err(PrepareError::Read)?;
                let image = CheckedImage::read(image).map_err(|error| match error {
                    SparseImageError::ReadStart(source) => PrepareError::Read(source),
                    source => PrepareError::SparseImage {
                        partition: partition.clone(),
                        source,
                    },
                })?;
                Self::Flash {
                    partition,
                    logical,
                    slot,
                    image,
                }
            }
            InstallStep::UpdateSuper { super_device } => Self::UpdateSuper {
                super_device,
                layout: files.super_empty().map_err(PrepareError::Read)?,
            },
        })
    }
}

impl<'r> PreparedInstall<'r> {
    /// Opens every file that the install `steps` write from `files` and checks each image, so
    /// that a missing file or a broken image stops the install before the phone is connected.
    ///
    /// # Errors
    ///
    /// Returns a [`PrepareError`] when a file cannot be opened or read, or a sparse image is
    /// broken.
    pub fn read(steps: InstallSteps<'r>, files: &impl ReleaseFiles) -> Result<Self, PrepareError> {
        let prepared = steps
            .steps
            .into_iter()
            .map(|step| Ok((step, PreparedStep::read(step, files)?)))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            release: steps.release,
            steps: prepared,
        })
    }

    #[must_use]
    pub fn release(&self) -> &'r Release {
        self.release
    }

    pub(crate) fn physical_images(
        &self,
    ) -> impl Iterator<Item = (&'r PartitionName, &'r FlashSlot, &CheckedImage)> {
        self.steps
            .iter()
            .filter_map(|(_, prepared)| match prepared {
                PreparedStep::Flash {
                    partition,
                    logical: false,
                    slot,
                    image,
                } => Some((*partition, *slot, image)),
                _ => None,
            })
    }

    /// Whether a step flashes the slot that the phone does not boot from.
    pub(crate) fn flashes_other_slot(&self) -> bool {
        self.steps.iter().any(|(_, prepared)| {
            matches!(
                prepared,
                PreparedStep::Flash {
                    slot: FlashSlot::Other,
                    ..
                }
            )
        })
    }

    /// Finds the partition of every flash step on the phone with `slots`, so that a check that
    /// did not read the other slot stops the install before its first command.
    fn check_flash_targets<E>(&self, slots: &PhoneSlots) -> Result<(), FastbootError<E>> {
        self.steps
            .iter()
            .try_for_each(|(_, prepared)| match prepared {
                PreparedStep::Flash {
                    partition, slot, ..
                } => flash_target(self.release, partition, slot, slots).map(|_target| ()),
                PreparedStep::UpdateSuper { .. } => Ok(()),
            })
    }
}

/// Runs the prepared steps on the checked `phone` in fastbootd, then reboots it into the recovery,
/// and returns how the install ended. Each image goes out in downloads of the size that fastbootd
/// reported to the check.
///
/// # Errors
///
/// Returns the [`FastbootError`] that stops a step before the reboot into the recovery: the phone
/// refuses a command or replies unexpectedly, an image cannot be sent in downloads the phone
/// accepts, a file cannot be read while it is sent, or the link fails. It returns
/// [`FastbootError::OtherSlotUnread`] before the first command when a step flashes the other slot
/// and `phone` was checked without it.
pub async fn install<L: Link>(
    prepared: &PreparedInstall<'_>,
    phone: CheckedPhone<L>,
    on_progress: &mut dyn FnMut(InstallProgress<'_>),
) -> Result<InstallEnd<L::Error>, FastbootError<L::Error>> {
    let CheckedPhone {
        mut fastboot,
        slots,
        download_limit,
    } = phone;
    prepared.check_flash_targets(&slots)?;
    let count = prepared.steps.len();
    for (index, (step, prepared_step)) in prepared.steps.iter().enumerate() {
        on_progress(InstallProgress::Step {
            index,
            count,
            step: *step,
        });
        match prepared_step {
            PreparedStep::Flash {
                partition,
                logical,
                slot,
                image,
            } => {
                let target = flash_target(prepared.release, partition, slot, &slots)?;
                let downloads = image
                    .plan(download_limit)
                    .map_err(FastbootError::Split)?
                    .ok_or(FastbootError::CannotSend {
                        len: image.len(),
                        max_download: u64::from(download_limit),
                    })?;
                if *logical {
                    fastboot
                        .run(Command::ResizeLogicalPartition {
                            partition: &target,
                            size: downloads.written_len(),
                        })
                        .await?;
                }
                let total = downloads.sent_len();
                let mut sent = 0;
                let mut on_sent = |bytes| {
                    sent += bytes;
                    on_progress(InstallProgress::Sent { sent, total });
                };
                fastboot.flash(&target, &downloads, &mut on_sent).await?;
            }
            PreparedStep::UpdateSuper {
                super_device,
                layout,
            } => {
                if let Ok(status) = fastboot
                    .read_variable(&Variable::SnapshotUpdateStatus)
                    .await?
                    && status != NO_SNAPSHOT_UPDATE
                {
                    fastboot.run(Command::CancelSnapshotUpdate).await?;
                }
                fastboot
                    .download(&**layout, &mut |_layout_bytes| {})
                    .await?;
                fastboot
                    .run(Command::UpdateSuper(super_device.as_str()))
                    .await?;
            }
        }
    }
    Ok(fastboot
        .run(Command::RebootRecovery)
        .await
        .map_or_else(InstallEnd::RebootUnconfirmed, |()| InstallEnd::InRecovery))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use byte_io::{MemorySource, to_len};
    use sparse_image::{BLOCK_LEN, min_split_len};

    use super::*;
    use crate::Fastboot;
    use crate::test_images::{blocks_len, sparse_image};

    const DIGEST: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    #[derive(Debug, Eq, PartialEq)]
    enum Sent {
        Command(String),
        BodyPiece(usize),
    }

    #[derive(Clone, Copy)]
    enum CommandFailure {
        Refused,
        LinkLost,
    }

    struct FakePhone {
        failing: Option<(&'static str, CommandFailure)>,
        sent: Rc<RefCell<Vec<Sent>>>,
        body_left: u64,
        replies: VecDeque<String>,
    }

    impl Link for FakePhone {
        type Error = io::Error;

        // A whole number of packets of 512 bytes, the bulk packet size of USB 2.0 high speed, and
        // short enough that a body of a few blocks goes out in several pieces.
        const SEND_LIMIT: usize = 4096;

        async fn send(&mut self, bytes: &[u8]) -> Result<(), io::Error> {
            if self.body_left > 0 {
                self.body_left -= to_len(bytes.len());
                self.sent.borrow_mut().push(Sent::BodyPiece(bytes.len()));
                if self.body_left == 0 {
                    self.replies.push_back("OKAY".to_owned());
                }
                return Ok(());
            }
            let command = String::from_utf8(bytes.to_vec()).unwrap();
            let failure = self
                .failing
                .filter(|(failing, _)| *failing == command)
                .map(|(_, failure)| failure);
            let reply = if let Some(CommandFailure::LinkLost) = failure {
                return Err(io::ErrorKind::BrokenPipe.into());
            } else if let Some(CommandFailure::Refused) = failure {
                "FAILunknown command".to_owned()
            } else if let Some(len) = command.strip_prefix("download:") {
                self.body_left = u64::from_str_radix(len, 16).unwrap();
                format!("DATA{len}")
            } else {
                "OKAY".to_owned()
            };
            self.replies.push_back(reply);
            self.sent.borrow_mut().push(Sent::Command(command));
            Ok(())
        }

        async fn receive(&mut self, _limit: u32) -> Result<Vec<u8>, io::Error> {
            Ok(self
                .replies
                .pop_front()
                .expect("the installer reads a reply only after a command or a body")
                .into_bytes())
        }
    }

    struct StoredImages {
        boot: Vec<u8>,
        system: Vec<u8>,
    }

    impl ReleaseFiles for StoredImages {
        fn image(&self, partition: &PartitionName) -> Result<Rc<dyn ByteSource>, SourceError> {
            let bytes = match partition.as_str() {
                "boot" => &self.boot,
                "system" => &self.system,
                other => panic!("the release flashes no image of {other}"),
            };
            Ok(Rc::new(MemorySource::new(bytes.clone())))
        }

        fn super_empty(&self) -> Result<Rc<dyn ByteSource>, SourceError> {
            panic!("the release has no update-super step")
        }
    }

    fn boot_system_and_userdata_wipe_release() -> Release {
        release_with(
            r#"{"step": "flash", "partition": "boot", "logical": false},
               {"step": "reboot_fastboot"},
               {"step": "flash", "partition": "system", "logical": true},
               {"step": "erase", "partition": "userdata", "if_wipe": true}"#,
        )
    }

    fn release_with(install: &str) -> Release {
        Release::from_json(&format!(
            r#"{{
                "format": 1,
                "device": "spacewar",
                "build": "build",
                "requirements": [{{"variable": "product", "values": ["Spacewar"]}}],
                "sources": [],
                "images": {{
                    "boot": {{"kind": "shipped", "sha256": "{DIGEST}", "size": 1}},
                    "system": {{"kind": "shipped", "sha256": "{DIGEST}", "size": 1}},
                    "userdata": {{"kind": "shipped", "sha256": "{DIGEST}", "size": 1}}
                }},
                "install": [{install}],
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
                        "super_partition": {{
                            "groups": [{{"name": "main", "size": 1000000, "partitions": ["system"]}}],
                            "snapshots": false
                        }},
                        "ota_certificate": "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n"
                    }},
                    "partitions": {{"boot": [], "system": []}},
                    "payload_crc32": 0,
                    "signatures": {{"metadata": "AA==", "payload": "AA==", "whole_file": "AA=="}},
                    "sha256": "{DIGEST}",
                    "size": 1
                }}
            }}"#
        ))
        .unwrap()
    }

    struct Run {
        result: Result<InstallEnd<io::Error>, FastbootError<io::Error>>,
        sent: Vec<Sent>,
    }

    fn run_install(images: &StoredImages, download_limit: u64) -> Run {
        run_install_failing(images, download_limit, None)
    }

    fn run_install_failing(
        images: &StoredImages,
        download_limit: u64,
        failing: Option<(&'static str, CommandFailure)>,
    ) -> Run {
        let release = boot_system_and_userdata_wipe_release();
        run_release(&release, Some("b"), images, download_limit, failing)
    }

    /// The install of `release` on a phone that boots from slot a and that was checked with
    /// `other_slot`.
    fn run_release(
        release: &Release,
        other_slot: Option<&str>,
        images: &StoredImages,
        download_limit: u64,
        failing: Option<(&'static str, CommandFailure)>,
    ) -> Run {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let phone = FakePhone {
            failing,
            sent: Rc::clone(&sent),
            body_left: 0,
            replies: VecDeque::new(),
        };
        let checked = CheckedPhone {
            fastboot: Fastboot::new(phone, Box::new(|_message| {})),
            slots: PhoneSlots {
                current: "a".to_owned(),
                other: other_slot.map(str::to_owned),
            },
            download_limit: u32::try_from(download_limit).unwrap(),
        };
        let prepared = PreparedInstall::read(InstallSteps::of(release).unwrap(), images).unwrap();
        let mut on_progress = |_progress: InstallProgress<'_>| {};
        let future = pin!(install(&prepared, checked, &mut on_progress));
        let Poll::Ready(result) = future.poll(&mut Context::from_waker(Waker::noop())) else {
            panic!("the fake phone replies at once");
        };
        Run {
            result,
            sent: sent.take(),
        }
    }

    fn commands(sent: &[Sent]) -> Vec<&str> {
        sent.iter()
            .filter_map(|sent| match sent {
                Sent::Command(command) => Some(command.as_str()),
                Sent::BodyPiece(_) => None,
            })
            .collect()
    }

    fn images(system: Vec<u8>) -> StoredImages {
        StoredImages {
            boot: vec![1; 100],
            system,
        }
    }

    #[test]
    fn a_logical_partition_is_resized_to_the_blocks_that_its_sparse_image_describes() {
        let run = run_install(&images(sparse_image(3, 1)), 0x1000_0000);
        assert!(matches!(run.result.unwrap(), InstallEnd::InRecovery));
        let resize = format!("resize-logical-partition:system_a:{}", blocks_len(4));
        assert!(commands(&run.sent).contains(&resize.as_str()));
    }

    #[test]
    fn the_install_ends_with_a_reboot_into_the_recovery_and_erases_nothing() {
        let run = run_install(&images(sparse_image(3, 1)), 0x1000_0000);
        assert!(matches!(run.result.unwrap(), InstallEnd::InRecovery));
        let commands = commands(&run.sent);
        assert_eq!(commands.last(), Some(&"reboot-recovery"));
        assert!(
            !commands
                .iter()
                .any(|command| command.starts_with("erase:") || command.starts_with("format:"))
        );
    }

    #[test]
    fn the_install_skips_the_restart_into_fastbootd_and_asks_for_no_transfer_size() {
        let run = run_install(&images(sparse_image(3, 1)), 0x1000_0000);
        assert!(matches!(run.result.unwrap(), InstallEnd::InRecovery));
        let commands = commands(&run.sent);
        assert_eq!(
            commands
                .iter()
                .filter(|command| command.starts_with("reboot"))
                .collect::<Vec<_>>(),
            [&"reboot-recovery"]
        );
        assert!(!commands.contains(&"getvar:max-download-size"));
        assert!(commands.contains(&"flash:system_a"));
    }

    #[test]
    fn a_refused_reboot_into_the_recovery_ends_the_install_with_the_message_of_the_phone() {
        let run = run_install_failing(
            &images(sparse_image(3, 1)),
            0x1000_0000,
            Some(("reboot-recovery", CommandFailure::Refused)),
        );
        assert!(matches!(
            run.result.unwrap(),
            InstallEnd::RebootUnconfirmed(FastbootError::Failed { message, .. })
                if message == "unknown command"
        ));
    }

    #[test]
    fn a_link_lost_on_the_reboot_into_the_recovery_ends_the_install_unconfirmed() {
        let run = run_install_failing(
            &images(sparse_image(3, 1)),
            0x1000_0000,
            Some(("reboot-recovery", CommandFailure::LinkLost)),
        );
        assert!(matches!(
            run.result.unwrap(),
            InstallEnd::RebootUnconfirmed(FastbootError::Link(_))
        ));
    }

    #[test]
    fn a_refused_flash_stops_the_install() {
        let run = run_install_failing(
            &images(sparse_image(3, 1)),
            0x1000_0000,
            Some(("flash:boot_a", CommandFailure::Refused)),
        );
        assert!(
            matches!(run.result, Err(FastbootError::Failed { command, .. }) if command == "flash:boot_a")
        );
    }

    fn boot_on_both_slots_release() -> Release {
        release_with(
            r#"{"step": "flash", "partition": "boot", "logical": false},
               {"step": "flash", "partition": "boot", "logical": false, "slot": "other"}"#,
        )
    }

    #[test]
    fn an_image_for_the_other_slot_is_written_to_the_slot_after_the_current_one() {
        let run = run_release(
            &boot_on_both_slots_release(),
            Some("b"),
            &images(sparse_image(3, 1)),
            0x1000_0000,
            None,
        );
        assert!(matches!(run.result.unwrap(), InstallEnd::InRecovery));
        let flashed: Vec<_> = commands(&run.sent)
            .into_iter()
            .filter(|command| command.starts_with("flash:"))
            .collect();
        assert_eq!(flashed, ["flash:boot_a", "flash:boot_b"]);
    }

    #[test]
    fn a_phone_checked_without_its_other_slot_stops_before_the_first_command() {
        let run = run_release(
            &boot_on_both_slots_release(),
            None,
            &images(sparse_image(3, 1)),
            0x1000_0000,
            None,
        );
        assert!(matches!(
            run.result,
            Err(FastbootError::OtherSlotUnread { partition }) if partition.as_str() == "boot"
        ));
        assert_eq!(run.sent, []);
    }

    #[test]
    fn a_split_sparse_image_goes_out_in_downloads_of_whole_send_pieces() {
        let max_download_size = min_split_len(BLOCK_LEN);
        let run = run_install(&images(sparse_image(3, 1)), max_download_size);
        assert!(matches!(run.result.unwrap(), InstallEnd::InRecovery));
        let flashed = commands(&run.sent)
            .into_iter()
            .filter(|command| command.starts_with("flash:"))
            .count();
        assert_eq!(flashed, 1 + 3);
        for body in run
            .sent
            .split(|sent| matches!(sent, Sent::Command(_)))
            .filter(|body| !body.is_empty())
        {
            let (last, before) = body.split_last().unwrap();
            assert!(before.iter().all(|piece| *piece == Sent::BodyPiece(4096)));
            assert!(matches!(last, Sent::BodyPiece(len) if *len <= 4096));
        }
    }

    #[test]
    fn a_broken_sparse_image_stops_the_install_before_it_is_prepared() {
        let mut system = sparse_image(1, 1);
        system[4] = 9;
        let images = images(system);
        let release = boot_system_and_userdata_wipe_release();
        let prepared = PreparedInstall::read(InstallSteps::of(&release).unwrap(), &images);
        assert!(matches!(
            prepared,
            Err(PrepareError::SparseImage {
                partition,
                source: SparseImageError::MajorVersion(9),
            }) if partition.as_str() == "system"
        ));
    }

    #[test]
    fn a_release_that_flashes_userdata_is_refused_from_its_steps_alone() {
        let release = release_with(
            r#"{"step": "flash", "partition": "boot", "logical": false},
               {"step": "flash", "partition": "userdata", "logical": false}"#,
        );
        assert!(matches!(
            InstallSteps::of(&release),
            Err(PrepareError::UserDataPartition(partition)) if partition.as_str() == "userdata"
        ));
    }

    #[test]
    fn a_download_too_short_for_one_block_stops_before_the_resize() {
        let run = run_install(&images(sparse_image(3, 1)), min_split_len(BLOCK_LEN) - 1);
        assert!(matches!(run.result, Err(FastbootError::CannotSend { .. })));
        assert!(
            !commands(&run.sent)
                .iter()
                .any(|command| command.starts_with("resize-logical-partition:"))
        );
    }
}
