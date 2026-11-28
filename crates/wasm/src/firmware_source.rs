// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::slice;

use release::{Source, SourceIndex, StockPackage};

use crate::filled_ranges::StoredLayout;
use crate::stored_files::StoredName;

#[derive(Clone, Copy, Debug)]
pub(crate) enum FirmwareSource<'r> {
    OtaPackage(&'r StockPackage),
    ImageArchive(&'r [StockPackage]),
}

impl<'r> FirmwareSource<'r> {
    pub(crate) fn of(source: &'r Source) -> Self {
        match source {
            Source::OtaPackage(package) => Self::OtaPackage(package),
            Source::ImageArchive { parts } => Self::ImageArchive(parts),
            Source::Git(_) => {
                unreachable!(
                    "Release::new accepts stock files and images only from firmware sources"
                )
            }
        }
    }

    pub(crate) fn parts(self) -> &'r [StockPackage] {
        match self {
            Self::OtaPackage(package) => slice::from_ref(package),
            Self::ImageArchive(parts) => parts,
        }
    }

    /// The stored files of the parts of this firmware, the firmware of `source`.
    pub(crate) fn stored_parts(self, source: SourceIndex) -> impl Iterator<Item = StoredName<'r>> {
        (0..self.parts().len()).map(move |part| StoredName::StockPart {
            source,
            part,
            firmware: self,
        })
    }

    pub(crate) fn stored_extension(self) -> &'static str {
        match self {
            Self::OtaPackage(_) => "zip",
            Self::ImageArchive(_) => "7z",
        }
    }

    pub(crate) fn stored_layout(self) -> StoredLayout {
        match self {
            Self::OtaPackage(_) => StoredLayout::InArrivalOrder { end: 0 },
            Self::ImageArchive(_) => StoredLayout::AtPartOffsets,
        }
    }
}
