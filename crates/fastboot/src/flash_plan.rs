// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use release::{FlashSlot, PartitionName, Release, Step};

use crate::{FastbootError, PrepareError};

/// The partitions with user data: userdata holds /data, and metadata the keys that decrypt it.
const USER_DATA_PARTITIONS: [&str; 2] = ["userdata", "metadata"];

/// A step of the release that the installer runs. An erase step is none, since the installer
/// never erases. A reboot-fastboot step is none either: the phone already runs fastbootd from the
/// phone check. The install list of a release records the fastboot-info.txt of its build, and the
/// installer decides which of its commands it runs and where.
#[derive(Clone, Copy, Debug)]
pub enum InstallStep<'r> {
    Flash {
        partition: &'r PartitionName,
        logical: bool,
        slot: &'r FlashSlot,
    },
    UpdateSuper {
        super_device: &'r PartitionName,
    },
}

impl<'r> InstallStep<'r> {
    fn of(step: &'r Step) -> Result<Option<Self>, PrepareError> {
        Ok(match step {
            Step::Flash { partition, .. } if USER_DATA_PARTITIONS.contains(&partition.as_str()) => {
                return Err(PrepareError::UserDataPartition(partition.clone()));
            }
            Step::Flash {
                partition,
                logical,
                slot,
            } => Some(Self::Flash {
                partition,
                logical: *logical,
                slot,
            }),
            Step::UpdateSuper { super_device, .. } => Some(Self::UpdateSuper { super_device }),
            Step::RebootFastboot | Step::Erase { .. } => None,
        })
    }
}

/// The steps of a release that the install runs, checked against the release alone.
pub struct InstallSteps<'r> {
    pub(crate) release: &'r Release,
    pub(crate) steps: Vec<InstallStep<'r>>,
}

impl<'r> InstallSteps<'r> {
    /// The steps of `release` that the install runs.
    ///
    /// # Errors
    ///
    /// Returns [`PrepareError::UserDataPartition`] when the release flashes a partition with user
    /// data, which the installer never writes.
    pub fn of(release: &'r Release) -> Result<Self, PrepareError> {
        let steps = release
            .parts()
            .install
            .iter()
            .filter_map(|step| InstallStep::of(step).transpose())
            .collect::<Result<_, _>>()?;
        Ok(Self { release, steps })
    }

    #[must_use]
    pub fn release(&self) -> &'r Release {
        self.release
    }

    #[must_use]
    pub fn steps(&self) -> &[InstallStep<'r>] {
        &self.steps
    }
}

/// The slot after `current` of a phone with `slot_count` slots, when the phone has a slot besides
/// `current`, named as AOSP fastboot names it (`get_other_slot` in
/// system/core/fastboot/fastboot.cpp of android-17.0.0_r1, checked 2026-11-28).
pub(crate) fn other_slot(current: &str, slot_count: u64) -> Option<String> {
    let slots: Vec<String> = ('a'..='z')
        .zip(0..slot_count)
        .map(|(letter, _)| letter.to_string())
        .collect();
    let index = slots.iter().position(|slot| slot == current)?;
    slots
        .get((index + 1) % slots.len())
        .filter(|other| *other != current)
        .cloned()
}

/// The slot that the phone boots from, and the slot that a step flashing the other slot writes.
#[derive(Debug)]
pub(crate) struct PhoneSlots {
    pub(crate) current: String,
    /// The other slot, read only for a release that flashes it.
    pub(crate) other: Option<String>,
}

impl PhoneSlots {
    fn name(&self, slot: &FlashSlot) -> Option<&str> {
        match slot {
            FlashSlot::Current => Some(&self.current),
            FlashSlot::Other => self.other.as_deref(),
        }
    }
}

/// The partition that a step flashing `slot` of `partition` writes on the phone with `slots`.
///
/// # Errors
///
/// Returns [`FastbootError::OtherSlotUnread`] when the step flashes the other slot of a slotted
/// partition and `slots` holds no other slot.
pub(crate) fn flash_target<E>(
    release: &Release,
    partition: &PartitionName,
    slot: &FlashSlot,
    slots: &PhoneSlots,
) -> Result<String, FastbootError<E>> {
    if !release.parts().is_slotted(partition) {
        return Ok(partition.to_string());
    }
    let slot = slots
        .name(slot)
        .ok_or_else(|| FastbootError::OtherSlotUnread {
            partition: partition.clone(),
        })?;
    Ok(format!("{partition}_{slot}"))
}
