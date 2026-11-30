// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use futures_util::future::try_join_all;
use release::{SourceIndex, StockPackage};

use crate::host::HostFailure;
use crate::picked_files::Picked;

/// The byte at `offset` of a stock part that the probe of its address downloaded, which the part
/// store takes when the part opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ProbedByte {
    pub(crate) offset: u64,
    pub(crate) byte: u8,
}

/// How each part of a firmware is read: from the file that a person picked for it, or by range,
/// with the byte that its probe downloaded.
pub(crate) struct PickedParts<P = Picked> {
    picked: BTreeMap<usize, P>,
    probed: BTreeMap<usize, ProbedByte>,
}

pub(crate) enum PartReading<'p, P = Picked> {
    Picked(&'p P),
    /// By range, after the probe downloaded `probed`, `None` where the kept store of the part
    /// holds every byte of it and nothing was probed.
    ByRange {
        probed: Option<ProbedByte>,
    },
}

impl<P> PickedParts<P> {
    pub(crate) fn part(&self, index: usize) -> PartReading<'_, P> {
        self.picked.get(&index).map_or_else(
            || PartReading::ByRange {
                probed: self.probed.get(&index).copied(),
            },
            PartReading::Picked,
        )
    }
}

/// What the probes of the parts of a firmware found: the parts whose address cannot be read by
/// range, and the byte that the probe of each other part downloaded.
pub(crate) struct FirmwareProbes {
    pub(crate) to_pick: Vec<usize>,
    pub(crate) probed: BTreeMap<usize, ProbedByte>,
}

impl FirmwareProbes {
    pub(crate) fn with_picked<P>(&self, picked: BTreeMap<usize, P>) -> PickedParts<P> {
        PickedParts {
            picked,
            probed: self.probed.clone(),
        }
    }
}

enum PartProbe {
    HeldWhole,
    Read(ProbedByte),
    Refused,
}

/// Probes each part of `firmwares` whose kept store lacks a byte, at the first byte that
/// `first_missing_byte` names. Hands `on_read_by_range_only` each firmware without a part to pick
/// as soon as its probes answered, and returns the probes of the other firmwares.
pub(crate) async fn firmware_parts_to_pick(
    firmwares: &BTreeMap<SourceIndex, &[StockPackage]>,
    first_missing_byte: impl Fn(SourceIndex, usize) -> Option<u64>,
    read_byte_by_range: impl AsyncFn(&str, u64) -> Result<Option<u8>, HostFailure>,
    on_read_by_range_only: impl Fn(SourceIndex, PickedParts),
) -> Result<BTreeMap<SourceIndex, FirmwareProbes>, HostFailure> {
    let (first_missing_byte, read_byte_by_range, on_read_by_range_only) = (
        &first_missing_byte,
        &read_byte_by_range,
        &on_read_by_range_only,
    );
    let probes = firmwares.iter().map(|(&source, parts)| async move {
        let probes = probe_parts(
            parts,
            |part| first_missing_byte(source, part),
            read_byte_by_range,
        )
        .await?;
        if probes.to_pick.is_empty() {
            on_read_by_range_only(source, probes.with_picked(BTreeMap::new()));
            return Ok(None);
        }
        Ok::<_, HostFailure>(Some((source, probes)))
    });
    Ok(try_join_all(probes).await?.into_iter().flatten().collect())
}

async fn probe_parts(
    parts: &[StockPackage],
    first_missing_byte: impl Fn(usize) -> Option<u64>,
    read_byte_by_range: impl AsyncFn(&str, u64) -> Result<Option<u8>, HostFailure>,
) -> Result<FirmwareProbes, HostFailure> {
    let (first_missing_byte, read_byte_by_range) = (&first_missing_byte, &read_byte_by_range);
    let probes = try_join_all(parts.iter().enumerate().map(|(index, part)| async move {
        let Some(offset) = first_missing_byte(index) else {
            return Ok::<_, HostFailure>(PartProbe::HeldWhole);
        };
        Ok(
            match read_byte_by_range(part.address.as_str(), offset).await? {
                Some(byte) => PartProbe::Read(ProbedByte { offset, byte }),
                None => PartProbe::Refused,
            },
        )
    }))
    .await?;
    Ok(FirmwareProbes {
        to_pick: probes
            .iter()
            .enumerate()
            .filter(|(_, probe)| matches!(probe, PartProbe::Refused))
            .map(|(index, _)| index)
            .collect(),
        probed: probes
            .into_iter()
            .enumerate()
            .filter_map(|(index, probe)| match probe {
                PartProbe::Read(byte) => Some((index, byte)),
                PartProbe::HeldWhole | PartProbe::Refused => None,
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use futures_util::{FutureExt, future};
    use release::StockPackageAddress;
    use sha256::Sha256Digest;

    use super::*;

    const SENT_BYTE: u8 = 7;

    fn part(address: &str) -> StockPackage {
        let address: StockPackageAddress = address.parse().unwrap();
        StockPackage {
            file_name: address.file_name(),
            address,
            sha256: Sha256Digest::of(b""),
            size: 1,
        }
    }

    fn picked_parts(probes: &BTreeMap<SourceIndex, FirmwareProbes>) -> Vec<(SourceIndex, usize)> {
        probes
            .iter()
            .flat_map(|(&source, probes)| probes.to_pick.iter().map(move |&part| (source, part)))
            .collect()
    }

    #[test]
    fn each_part_is_asked_for_its_first_byte_and_only_the_parts_whose_address_refused_are_picked() {
        let parts = [
            part("https://mixed.example/refusing.7z"),
            part("https://serving.example/b.7z"),
            part("https://mixed.example/c.7z"),
        ];
        let asked = RefCell::new(Vec::new());

        let probes = probe_parts(
            &parts,
            |_| Some(0),
            async |address, offset| {
                asked.borrow_mut().push((address.to_owned(), offset));
                Ok((!address.ends_with("/refusing.7z")).then_some(SENT_BYTE))
            },
        )
        .now_or_never()
        .unwrap()
        .unwrap();

        assert_eq!(probes.to_pick, [0]);
        let sent = ProbedByte {
            offset: 0,
            byte: SENT_BYTE,
        };
        assert_eq!(probes.probed, BTreeMap::from([(1, sent), (2, sent)]));
        assert_eq!(
            *asked.borrow(),
            [
                ("https://mixed.example/refusing.7z".to_owned(), 0),
                ("https://serving.example/b.7z".to_owned(), 0),
                ("https://mixed.example/c.7z".to_owned(), 0)
            ]
        );
    }

    #[test]
    fn a_probe_asks_for_the_first_byte_that_the_kept_store_lacks_and_hands_it_to_the_part() {
        let parts = [
            part("https://serving.example/whole.7z"),
            part("https://serving.example/started.7z"),
        ];
        let first_missing = [None, Some(500)];
        let asked = RefCell::new(Vec::new());

        let probes = probe_parts(
            &parts,
            |index| first_missing[index],
            async |address, offset| {
                asked.borrow_mut().push((address.to_owned(), offset));
                Ok(Some(SENT_BYTE))
            },
        )
        .now_or_never()
        .unwrap()
        .unwrap();

        assert_eq!(
            *asked.borrow(),
            [("https://serving.example/started.7z".to_owned(), 500)]
        );
        let parts = probes.with_picked(BTreeMap::<usize, u8>::new());
        assert!(matches!(
            parts.part(0),
            PartReading::ByRange { probed: None }
        ));
        assert!(matches!(
            parts.part(1),
            PartReading::ByRange {
                probed: Some(ProbedByte {
                    offset: 500,
                    byte: SENT_BYTE
                })
            }
        ));
    }

    #[test]
    fn a_firmware_whose_parts_all_read_by_range_is_ready_while_other_probes_still_wait() {
        let firmwares = [
            [part("https://serving.example/ranged.7z")],
            [part("https://slow.example/firmware.7z")],
        ];
        let firmwares = BTreeMap::from([
            (SourceIndex(0), &firmwares[0][..]),
            (SourceIndex(1), &firmwares[1][..]),
        ]);
        let ready = RefCell::new(Vec::new());

        let probes = firmware_parts_to_pick(
            &firmwares,
            |_, _| Some(0),
            async |address, _| {
                if address.starts_with("https://slow.example/") {
                    future::pending::<()>().await;
                }
                Ok(Some(SENT_BYTE))
            },
            |source, _| ready.borrow_mut().push(source),
        );

        assert!(probes.now_or_never().is_none());
        assert_eq!(*ready.borrow(), [SourceIndex(0)]);
    }

    #[test]
    fn the_parts_to_pick_are_listed_by_source_in_part_order() {
        let firmwares = [
            [
                part("https://mixed.example/a.7z"),
                part("https://serving.example/b.7z"),
            ],
            [
                part("https://mixed.example/c.7z"),
                part("https://mixed.example/d.7z"),
            ],
        ];
        let firmwares = BTreeMap::from([
            (SourceIndex(0), &firmwares[0][..]),
            (SourceIndex(1), &firmwares[1][..]),
        ]);

        let probes = firmware_parts_to_pick(
            &firmwares,
            |_, _| Some(0),
            async |address, _| {
                Ok(address
                    .starts_with("https://serving.example/")
                    .then_some(SENT_BYTE))
            },
            |_, _| {},
        )
        .now_or_never()
        .unwrap()
        .unwrap();

        assert_eq!(
            picked_parts(&probes),
            [
                (SourceIndex(0), 0),
                (SourceIndex(1), 0),
                (SourceIndex(1), 1)
            ]
        );
    }
}
