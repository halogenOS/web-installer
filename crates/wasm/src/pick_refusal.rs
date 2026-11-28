// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt::{self, Display, Formatter};

use byte_io::SourceError;
use serde::{Deserialize, Serialize, Serializer};
use tsify::Tsify;

use crate::host::HostFailure;
use crate::page_failure::InstallFailure;
use crate::release_files_failure::NextStep;
use crate::shown_size::ShownSize;

#[derive(Debug)]
pub(crate) enum PickRefusal {
    NoAskedFileOfSize { len: u64 },
    ContentDiffers { asked: String },
    ContentMatchesNoneOfSize { len: u64 },
    Unreadable(PickReadFault),
}

impl PickRefusal {
    fn next_step(&self) -> NextStep {
        match self {
            Self::NoAskedFileOfSize { .. } => NextStep::ChooseDownloadedFiles,
            Self::ContentDiffers { asked } => NextStep::DownloadAskedAgain {
                asked: asked.clone(),
            },
            &Self::ContentMatchesNoneOfSize { len } => NextStep::DownloadAgainOfSize { len },
            Self::Unreadable(_) => NextStep::ChoosePickAgain,
        }
    }
}

impl Display for PickRefusal {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAskedFileOfSize { len } => write!(
                f,
                "This file is none of the files above. It has {len} bytes, and none of them has \
                 that size"
            ),
            Self::ContentDiffers { asked } => write!(
                f,
                "This file has the size of {asked}, but its content is different"
            ),
            &Self::ContentMatchesNoneOfSize { len } => write!(
                f,
                "This file is {}, like several files above, but its content matches none of them",
                ShownSize(len)
            ),
            Self::Unreadable(fault) => write!(f, "The browser could not read this file: {fault}"),
        }
    }
}

impl Serialize for PickRefusal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        InstallFailure::new(self, self.next_step().text()).serialize(serializer)
    }
}

#[derive(Debug, Deserialize, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum PickReadFault {
    Host(HostFailure),
    BodyChanged,
}

impl PickReadFault {
    pub(crate) fn of_fixable(source: &SourceError) -> Option<Self> {
        match source {
            SourceError::BodyChanged => Some(Self::BodyChanged),
            _ => HostFailure::of_read_error(source)
                .filter(|failure| !failure.is_contract_violation())
                .map(Self::Host),
        }
    }
}

impl Display for PickReadFault {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host(failure) => failure.fmt(f),
            Self::BodyChanged => SourceError::BodyChanged.fmt(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn only_a_read_error_that_choosing_the_file_again_can_fix_refuses_the_pick() {
        let fixable = [
            SourceError::Host {
                name: "NotReadableError".to_owned(),
                message: "The file could not be read.".to_owned(),
            },
            SourceError::Io(io::Error::from(HostFailure::storage_full("no room left"))),
            SourceError::BodyChanged,
        ];
        let defects = [
            SourceError::from(HostFailure::contract_violation(
                "read must return a Uint8Array",
            )),
            SourceError::PastEnd {
                offset: 4,
                len: 4,
                size: 6,
            },
        ];

        assert!(
            fixable
                .iter()
                .all(|source| PickReadFault::of_fixable(source).is_some())
        );
        assert!(
            defects
                .iter()
                .all(|source| PickReadFault::of_fixable(source).is_none())
        );
    }
}
