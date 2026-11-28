// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use futures_util::future::try_join_all;
use release::{SourceIndex, StockPackage};

use crate::host::HostFailure;
use crate::picked_files::Picked;

pub(crate) struct PickedParts<P = Picked>(BTreeMap<usize, P>);

impl<P> From<BTreeMap<usize, P>> for PickedParts<P> {
    fn from(parts: BTreeMap<usize, P>) -> Self {
        Self(parts)
    }
}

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

pub(crate) async fn firmware_parts_to_pick(
    firmwares: &BTreeMap<SourceIndex, &[StockPackage]>,
    can_read_by_range: impl AsyncFn(&str) -> Result<bool, HostFailure>,
    on_read_by_range_only: impl Fn(SourceIndex),
) -> Result<Vec<(SourceIndex, usize)>, HostFailure> {
    let (can_read_by_range, on_read_by_range_only) = (&can_read_by_range, &on_read_by_range_only);
    let probes = firmwares.iter().map(|(&source, parts)| async move {
        let to_pick = parts_to_pick(parts, can_read_by_range).await?;
        if to_pick.is_empty() {
            on_read_by_range_only(source);
        }
        Ok::<_, HostFailure>(to_pick.into_iter().map(move |part| (source, part)))
    });
    Ok(try_join_all(probes).await?.into_iter().flatten().collect())
}

async fn parts_to_pick(
    parts: &[StockPackage],
    can_read_by_range: impl AsyncFn(&str) -> Result<bool, HostFailure>,
) -> Result<Vec<usize>, HostFailure> {
    let readable = try_join_all(
        parts
            .iter()
            .map(|part| can_read_by_range(part.address.as_str())),
    )
    .await?;
    Ok(readable
        .into_iter()
        .enumerate()
        .filter(|&(_, readable)| !readable)
        .map(|(index, _)| index)
        .collect())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use futures_util::{FutureExt, future};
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
    fn each_part_is_asked_for_a_range_and_only_the_parts_whose_address_refused_are_picked() {
        let parts = [
            part("https://mixed.example/refusing.7z"),
            part("https://serving.example/b.7z"),
            part("https://mixed.example/c.7z"),
        ];
        let asked = RefCell::new(Vec::new());

        let to_pick = parts_to_pick(&parts, async |address| {
            asked.borrow_mut().push(address.to_owned());
            Ok(!address.ends_with("/refusing.7z"))
        })
        .now_or_never()
        .unwrap()
        .unwrap();

        assert_eq!(to_pick, [0]);
        assert_eq!(
            *asked.borrow(),
            [
                "https://mixed.example/refusing.7z",
                "https://serving.example/b.7z",
                "https://mixed.example/c.7z"
            ]
        );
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
            async |address| {
                if address.starts_with("https://slow.example/") {
                    future::pending::<()>().await;
                }
                Ok(true)
            },
            |source| ready.borrow_mut().push(source),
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

        let to_pick = firmware_parts_to_pick(
            &firmwares,
            async |address| Ok(address.starts_with("https://serving.example/")),
            |_| {},
        )
        .now_or_never()
        .unwrap()
        .unwrap();

        assert_eq!(
            to_pick,
            [
                (SourceIndex(0), 0),
                (SourceIndex(1), 0),
                (SourceIndex(1), 1)
            ]
        );
    }
}
