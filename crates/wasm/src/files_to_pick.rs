// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use futures_util::future::try_join;
use release::{SourceIndex, StockPackage};

use crate::file_fetches::Fetch;
use crate::keyed_picks::KeyedPicks;
use crate::page::Storage;
use crate::picked_files::{AskedFile, AskedFiles, AskedGroup, pick_asked_files};
use crate::picked_release_files::{PickedReleaseFiles, release_files_to_pick};
use crate::release_files_failure::ReleaseFilesError;
use crate::step_graph::{ResultToFill, ResultsToFill};
use crate::stock_firmware_picks::{PickedParts, firmware_parts_to_pick};

pub(crate) async fn pick_files_the_page_cannot_download<'f, 'a: 'f>(
    storage: &Storage,
    release_fetches: impl IntoIterator<Item = &'f Fetch<'a>>,
    firmwares: &BTreeMap<SourceIndex, &[StockPackage]>,
    release_files: &ResultToFill<PickedReleaseFiles>,
    firmware_parts: &ResultsToFill<SourceIndex, PickedParts>,
) -> Result<(), ReleaseFilesError> {
    let release = async {
        let asked = release_files_to_pick(storage, release_fetches).await?;
        if asked.is_empty() {
            release_files.fill(PickedReleaseFiles::default());
        }
        Ok::<_, ReleaseFilesError>(asked)
    };
    let firmware = async {
        Ok(firmware_parts_to_pick(
            firmwares,
            async |address| storage.can_read_by_range(address).await,
            |source| firmware_parts.fill(&source, PickedParts::default()),
        )
        .await?)
    };
    let (release_asked, firmware_awaited) = try_join(release, firmware).await?;
    let firmware_asked: Vec<AskedFile<'_>> = firmware_awaited
        .iter()
        .map(|&(source, part)| AskedFile::from(&firmwares[&source][part]))
        .collect();
    let groups: Vec<AskedGroup<'_>> = [
        (AskedFiles::ReleaseFiles, release_asked.as_slice()),
        (AskedFiles::StockFirmware, firmware_asked.as_slice()),
    ]
    .into_iter()
    .filter(|(_, files)| !files.is_empty())
    .map(|(kind, files)| AskedGroup { kind, files })
    .collect();
    let mut release_picks =
        KeyedPicks::new((0..release_asked.len()).map(|index| ((), index)).collect());
    let mut firmware_picks = KeyedPicks::new(firmware_awaited);
    pick_asked_files(storage, &groups, |place, picked| match place.group {
        AskedFiles::ReleaseFiles => {
            if let Some(((), picked)) = release_picks.take(place.index, picked) {
                release_files.fill(PickedReleaseFiles::of(&release_asked, picked));
            }
        }
        AskedFiles::StockFirmware => {
            if let Some((source, parts)) = firmware_picks.take(place.index, picked) {
                firmware_parts.fill(&source, parts.into());
            }
        }
    })
    .await
}
