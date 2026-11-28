// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use release::{PartitionName, Release, Step};

use crate::PrepareError;

/// The partitions with user data: userdata holds /data, and metadata the keys that decrypt it.
const USER_DATA_PARTITIONS: [&str; 2] = ["userdata", "metadata"];

/// A step of the release that the installer runs. An erase step is none, since the installer
/// never erases.
#[derive(Clone, Copy)]
pub(crate) enum RunStep<'r> {
    Flash {
        partition: &'r PartitionName,
        logical: bool,
    },
    RebootFastboot,
    UpdateSuper {
        super_device: &'r PartitionName,
    },
}

impl<'r> RunStep<'r> {
    fn of(step: &'r Step) -> Result<Option<Self>, PrepareError> {
        Ok(match step {
            Step::Flash { partition, .. } if USER_DATA_PARTITIONS.contains(&partition.as_str()) => {
                return Err(PrepareError::UserDataPartition(partition.clone()));
            }
            Step::Flash { partition, logical } => Some(Self::Flash {
                partition,
                logical: *logical,
            }),
            Step::RebootFastboot => Some(Self::RebootFastboot),
            Step::UpdateSuper { super_device, .. } => Some(Self::UpdateSuper { super_device }),
            Step::Erase { .. } => None,
        })
    }
}

/// The steps of a release that the install runs, checked against the release alone.
pub struct InstallSteps<'r> {
    pub(crate) release: &'r Release,
    pub(crate) steps: Vec<(&'r Step, RunStep<'r>)>,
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
            .filter_map(|step| RunStep::of(step).transpose().map(|run| Ok((step, run?))))
            .collect::<Result<_, _>>()?;
        Ok(Self { release, steps })
    }

    #[must_use]
    pub fn steps(&self) -> Vec<&'r Step> {
        self.steps.iter().map(|(step, _)| *step).collect()
    }
}

pub(crate) fn flash_target(release: &Release, partition: &PartitionName, slot: &str) -> String {
    if release.parts().is_slotted(partition) {
        format!("{partition}_{slot}")
    } else {
        partition.to_string()
    }
}
