// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use release::{Image, PartitionName, Release, ReleaseFile, Step, payload_images};

use crate::release_files_failure::ReleaseFilesError;
use crate::releases::PublishedRelease;
use crate::remote_file::RemoteFile;
use crate::stored_files::{Destination, StoredName};

#[derive(Clone, Copy)]
pub(crate) enum ImagesFor {
    Install,
    Package,
}

impl ImagesFor {
    pub(crate) fn images(self, release: &Release) -> Vec<(&PartitionName, &Image)> {
        let parts = release.parts();
        match self {
            Self::Install => parts
                .images
                .iter()
                .filter(|(partition, _)| {
                    parts.install.iter().any(|step| {
                        matches!(step, Step::Flash { partition: flashed, .. } if flashed == *partition)
                    })
                })
                .collect(),
            Self::Package => payload_images(&parts.images, &parts.package.partitions).collect(),
        }
    }

    pub(crate) fn steps(self, release: &Release) -> Vec<&Step> {
        match self {
            Self::Install => fastboot::install_steps(release),
            Self::Package => release.parts().install.iter().collect(),
        }
    }

    pub(crate) fn super_layouts(
        self,
        release: &Release,
        published: &PublishedRelease,
    ) -> Result<Vec<(RemoteFile, Destination<'static>)>, ReleaseFilesError> {
        match self {
            Self::Install => release
                .parts()
                .install
                .iter()
                .filter_map(|step| match step {
                    Step::UpdateSuper { sha256, size, .. } => {
                        Some(published.asset(ReleaseFile::SuperEmpty).map(|file| {
                            let to = Destination {
                                name: StoredName::SuperEmpty,
                                offset: 0,
                                size: *size,
                                sha256: *sha256,
                            };
                            (file, to)
                        }))
                    }
                    Step::Flash { .. } | Step::RebootFastboot | Step::Erase { .. } => None,
                })
                .collect(),
            Self::Package => Ok(Vec::new()),
        }
    }
}
