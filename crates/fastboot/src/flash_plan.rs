// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use release::{PartitionName, Release, Step};

use crate::PrepareError;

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
                partition, logical, ..
            } => Some(Self::Flash {
                partition,
                logical: *logical,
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

pub(crate) fn flash_target(release: &Release, partition: &PartitionName, slot: &str) -> String {
    if release.parts().is_slotted(partition) {
        format!("{partition}_{slot}")
    } else {
        partition.to_string()
    }
}
