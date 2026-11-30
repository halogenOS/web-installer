// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use futures_util::FutureExt;
use futures_util::future;
use futures_util::stream::{self, Stream, TryStreamExt};
use release::{SourceIndex, StockPackage};

use crate::file_fetches::Fetch;
use crate::host::HostFailure;
use crate::keyed_picks::KeyedPicks;
use crate::page::Storage;
use crate::picked_files::{
    AskedFile, AskedFiles, AskedGroup, GroupToPick, Picked, pick_asked_files,
};
use crate::picked_release_files::{PickedReleaseFiles, release_files_to_pick};
use crate::release_files_failure::ReleaseFilesError;
use crate::step_graph::{ResultToFill, ResultsToFill};
use crate::stock_firmware_picks::{FirmwareProbes, PickedParts, firmware_parts_to_pick};

pub(crate) async fn pick_files_the_page_cannot_download<'f, 'a: 'f>(
    storage: &Storage,
    release_fetches: impl IntoIterator<Item = &'f Fetch<'a>>,
    firmwares: &BTreeMap<SourceIndex, &[StockPackage]>,
    first_missing_byte: impl Fn(SourceIndex, usize) -> Option<u64>,
    release_files: &ResultToFill<PickedReleaseFiles>,
    firmware_parts: &ResultsToFill<SourceIndex, PickedParts>,
) -> Result<(), ReleaseFilesError> {
    let asked = asked_groups(
        release_files_to_pick(storage, release_fetches),
        firmware_parts_to_pick(
            firmwares,
            first_missing_byte,
            async |address, offset| storage.read_byte_by_range(address, offset).await,
            |source, parts| firmware_parts.fill(&source, parts),
        ),
        firmwares,
        |picked| release_files.fill(picked),
        |source, parts| firmware_parts.fill(&source, parts),
    );
    pick_asked_files(storage, asked).await
}

/// Yields the group of the release files and the group of the firmware parts, each once its own
/// checks answered and only if they found a file to ask. A group that asks nothing fills its
/// results at once.
fn asked_groups<'p, 'r: 'p>(
    release_check: impl Future<Output = Result<Vec<AskedFile<'r>>, ReleaseFilesError>>,
    firmware_check: impl Future<Output = Result<BTreeMap<SourceIndex, FirmwareProbes>, HostFailure>>,
    firmwares: &'p BTreeMap<SourceIndex, &'p [StockPackage]>,
    fill_release_files: impl Fn(PickedReleaseFiles) + 'p,
    fill_firmware_parts: impl Fn(SourceIndex, PickedParts) + 'p,
) -> impl Stream<Item = Result<GroupToPick<'p>, ReleaseFilesError>> {
    let release = async move {
        let asked: Vec<AskedFile<'p>> = release_check.await?;
        if asked.is_empty() {
            fill_release_files(PickedReleaseFiles::default());
            return Ok(None);
        }
        let awaited = (0..asked.len()).map(|index| ((), index)).collect();
        let named = asked.clone();
        Ok(Some(group_to_pick(
            AskedFiles::ReleaseFiles,
            asked,
            awaited,
            move |(), picked| fill_release_files(PickedReleaseFiles::of(&named, picked)),
        )))
    };
    let firmware = async move {
        let probes = firmware_check.await?;
        let awaited: Vec<(SourceIndex, usize)> = probes
            .iter()
            .flat_map(|(&source, probes)| probes.to_pick.iter().map(move |&part| (source, part)))
            .collect();
        let asked = awaited
            .iter()
            .map(|&(source, part)| AskedFile::from(&firmwares[&source][part]))
            .collect();
        Ok((!awaited.is_empty()).then(|| {
            group_to_pick(
                AskedFiles::StockFirmware,
                asked,
                awaited,
                move |source, picked| {
                    fill_firmware_parts(source, probes[&source].with_picked(picked));
                },
            )
        }))
    };
    stream::select(release.into_stream(), firmware.into_stream()).try_filter_map(future::ok)
}

/// The group of `files`, whose file at index `i` is part `awaited[i].1` of key `awaited[i].0`.
/// Each key is filled once its last part is chosen.
fn group_to_pick<'p, K: Ord + Copy + 'p>(
    kind: AskedFiles,
    files: Vec<AskedFile<'p>>,
    awaited: Vec<(K, usize)>,
    fill: impl Fn(K, BTreeMap<usize, Picked>) + 'p,
) -> GroupToPick<'p> {
    let mut picks = KeyedPicks::new(awaited);
    GroupToPick {
        group: AskedGroup { kind, files },
        on_chosen: Box::new(move |index, picked| {
            if let Some((key, parts)) = picks.take(index, picked) {
                fill(key, parts);
            }
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::future::poll_fn;
    use std::pin::pin;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use byte_io::MemorySource;
    use release::StockPackageAddress;
    use sha256::Sha256Digest;
    use wasm_bindgen::JsValue;

    use super::*;
    use crate::stock_firmware_picks::PartReading;

    type ReleaseCheck = Result<Vec<AskedFile<'static>>, ReleaseFilesError>;

    fn part(address: &str) -> StockPackage {
        let address: StockPackageAddress = address.parse().unwrap();
        StockPackage {
            file_name: address.file_name(),
            address,
            sha256: Sha256Digest::of(b""),
            size: 1,
        }
    }

    fn picked(name: &str) -> Picked {
        Picked {
            name: name.to_owned(),
            file: JsValue::NULL,
            bytes: Rc::new(MemorySource::new(Vec::new())),
        }
    }

    #[test]
    fn the_firmware_group_is_asked_and_takes_its_picks_while_the_release_files_are_still_checked() {
        let parts = [part("https://refusing.example/logical.7z")];
        let firmwares = BTreeMap::from([(SourceIndex(0), &parts[..])]);
        let release_answer = Cell::<Option<ReleaseCheck>>::new(None);
        let firmware_filled = RefCell::new(Vec::new());
        let asked = asked_groups(
            poll_fn(|_| release_answer.take().map_or(Poll::Pending, Poll::Ready)),
            future::ready(Ok(BTreeMap::from([(
                SourceIndex(0),
                FirmwareProbes {
                    to_pick: vec![0],
                    probed: BTreeMap::new(),
                },
            )]))),
            &firmwares,
            |_| panic!("the release files are still checked"),
            |source, parts: PickedParts| {
                let name = match parts.part(0) {
                    PartReading::Picked(picked) => Some(picked.name.clone()),
                    PartReading::ByRange { .. } => None,
                };
                firmware_filled.borrow_mut().push((source, name));
            },
        );
        let mut asked = pin!(asked);
        let mut context = Context::from_waker(Waker::noop());

        let Poll::Ready(Some(Ok(mut firmware))) = asked.as_mut().poll_next(&mut context) else {
            panic!("the firmware group is asked once its checks answered");
        };
        assert_eq!(firmware.group.kind, AskedFiles::StockFirmware);
        assert_eq!(firmware.group.files[0].file_name, "logical.7z");
        (firmware.on_chosen)(0, picked("logical.7z"));

        assert_eq!(
            *firmware_filled.borrow(),
            [(SourceIndex(0), Some("logical.7z".to_owned()))]
        );
        assert!(asked.as_mut().poll_next(&mut context).is_pending());
    }

    #[test]
    fn the_groups_end_only_once_every_check_answered_and_a_group_asking_nothing_fills_at_once() {
        let firmwares = BTreeMap::new();
        let release_answer = Cell::<Option<ReleaseCheck>>::new(None);
        let release_filled = Cell::new(0);
        let asked = asked_groups(
            poll_fn(|_| release_answer.take().map_or(Poll::Pending, Poll::Ready)),
            future::ready(Ok(BTreeMap::new())),
            &firmwares,
            |_| release_filled.set(release_filled.get() + 1),
            |_, _| panic!("no firmware part is asked"),
        );
        let mut asked = pin!(asked);
        let mut context = Context::from_waker(Waker::noop());

        assert!(asked.as_mut().poll_next(&mut context).is_pending());
        assert_eq!(release_filled.get(), 0);

        release_answer.set(Some(Ok(Vec::new())));
        assert!(matches!(
            asked.as_mut().poll_next(&mut context),
            Poll::Ready(None)
        ));
        assert_eq!(release_filled.get(), 1);
    }
}
