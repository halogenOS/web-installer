// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use futures_util::future::try_join_all;
use release::{SourceIndex, StockPackage};

use crate::host::HostFailure;
use crate::page::Storage;
use crate::picked_files::{AskedFile, AskedFiles, FilePicker, Picked, PickedFileCheck};
use crate::release_files_failure::ReleaseFilesError;
use crate::step_graph::ResultsToFill;

pub(crate) struct PickedParts<P = Picked>(BTreeMap<usize, P>);

impl<P> Default for PickedParts<P> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<P> PickedParts<P> {
    pub(crate) fn part(&self, index: usize) -> Option<&P> {
        self.0.get(&index)
    }
}

pub(crate) async fn pick_stock_firmware_parts(
    storage: &Storage,
    file_picker: &FilePicker<'_>,
    firmwares: &BTreeMap<SourceIndex, &[StockPackage]>,
    results: &ResultsToFill<SourceIndex, PickedParts>,
) -> Result<(), ReleaseFilesError> {
    let probes = firmwares.values().map(|parts| {
        parts_to_pick(parts, async |address| {
            storage.can_read_by_range(address).await
        })
    });
    let mut picks = FirmwarePicks::new(
        firmwares
            .keys()
            .copied()
            .zip(try_join_all(probes).await?)
            .collect(),
    );
    for source in picks.read_by_range_only() {
        results.fill(&source, PickedParts::default());
    }
    let asked: Vec<AskedFile<'_>> = picks
        .awaited
        .iter()
        .map(|(source, part)| AskedFile::from(&firmwares[source][*part]))
        .collect();
    file_picker
        .pick_each_file(
            AskedFiles::StockFirmware,
            &asked,
            PickedFileCheck::Identity,
            |index, pick| {
                if let Some((source, parts)) = picks.take(index, pick) {
                    results.fill(&source, parts);
                }
            },
        )
        .await
}

async fn parts_to_pick(
    parts: &[StockPackage],
    can_read_by_range: impl AsyncFn(&str) -> Result<bool, HostFailure>,
) -> Result<Vec<usize>, HostFailure> {
    let mut refusing_hosts = BTreeSet::new();
    let mut to_pick = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let host = part.address.host();
        if refusing_hosts.contains(host) || !can_read_by_range(part.address.as_str()).await? {
            let _refused_before = refusing_hosts.insert(host);
            to_pick.push(index);
        }
    }
    Ok(to_pick)
}

struct FirmwarePicks<P> {
    to_pick: BTreeMap<SourceIndex, Vec<usize>>,
    awaited: Vec<(SourceIndex, usize)>,
    picked: BTreeMap<SourceIndex, PickedParts<P>>,
}

impl<P> FirmwarePicks<P> {
    fn new(to_pick: BTreeMap<SourceIndex, Vec<usize>>) -> Self {
        let awaited = to_pick
            .iter()
            .flat_map(|(&source, parts)| parts.iter().map(move |&part| (source, part)))
            .collect();
        Self {
            to_pick,
            awaited,
            picked: BTreeMap::new(),
        }
    }

    fn read_by_range_only(&self) -> Vec<SourceIndex> {
        self.to_pick
            .iter()
            .filter(|(_, parts)| parts.is_empty())
            .map(|(&source, _)| source)
            .collect()
    }

    fn take(&mut self, index: usize, pick: P) -> Option<(SourceIndex, PickedParts<P>)> {
        let (source, part) = self.awaited[index];
        let parts = self.picked.entry(source).or_default();
        let _no_earlier_pick = parts.0.insert(part, pick);
        (parts.0.len() == self.to_pick[&source].len()).then(|| (source, std::mem::take(parts)))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use futures_util::FutureExt;
    use release::StockPackageAddress;
    use sha256::Sha256Digest;

    use super::*;

    fn part(address: &str) -> StockPackage {
        let address: StockPackageAddress = address.parse().unwrap();
        StockPackage {
            file_name: address.file_name(),
            address,
            sha256: Sha256Digest::of(b""),
            size: 1,
        }
    }

    #[test]
    fn the_later_parts_on_a_host_that_refused_a_range_are_picked_without_asking_it_again() {
        let parts = [
            part("https://refusing.example/a.7z"),
            part("https://serving.example/b.7z"),
            part("https://refusing.example/c.7z"),
        ];
        let asked = RefCell::new(Vec::new());

        let to_pick = parts_to_pick(&parts, async |address| {
            asked.borrow_mut().push(address.to_owned());
            Ok(!address.starts_with("https://refusing.example/"))
        })
        .now_or_never()
        .unwrap()
        .unwrap();

        assert_eq!(to_pick, [0, 2]);
        assert_eq!(
            *asked.borrow(),
            [
                "https://refusing.example/a.7z",
                "https://serving.example/b.7z"
            ]
        );
    }

    #[test]
    fn a_firmware_is_ready_once_its_last_part_is_picked_or_at_once_when_every_part_reads_by_range()
    {
        let (logical, firmware, ranged) = (SourceIndex(0), SourceIndex(1), SourceIndex(2));
        let mut picks = FirmwarePicks::new(BTreeMap::from([
            (logical, vec![0, 2]),
            (firmware, vec![1]),
            (ranged, Vec::new()),
        ]));

        assert_eq!(picks.read_by_range_only(), [ranged]);
        assert_eq!(picks.awaited, [(logical, 0), (logical, 2), (firmware, 1)]);
        assert!(picks.take(1, "logical part 2").is_none());
        let (ready, parts) = picks.take(2, "firmware part 1").unwrap();
        assert_eq!(ready, firmware);
        assert_eq!(parts.part(1), Some(&"firmware part 1"));
        let (ready, parts) = picks.take(0, "logical part 0").unwrap();
        assert_eq!(ready, logical);
        assert_eq!(
            [parts.part(0), parts.part(2)],
            [Some(&"logical part 0"), Some(&"logical part 2")]
        );
    }
}
