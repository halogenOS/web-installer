// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use tsify::Tsify;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::non_empty::NonEmpty;
use crate::pick_refusal::PickRefusal;
use crate::picked_files::{AskedFile, AskedFiles, AskedGroup, PickedContent};
use crate::progress::{AskedGroupReport, AwaitedFile, AwaitedFileState, Progress};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize, Tsify)]
#[serde(transparent)]
pub(crate) struct PickId(u32);

#[derive(Debug, Serialize, Tsify)]
pub(crate) struct ShownPick {
    pick: PickId,
    name: String,
    state: PickState,
}

#[derive(Debug, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum PickState {
    Checking {
        #[serde(skip)]
        len: u64,
    },
    Refused {
        #[tsify(type = "InstallFailure")]
        refusal: PickRefusal,
    },
}

#[wasm_bindgen(typescript_custom_section)]
const PICK_STATE_KIND_DECLARATION: &str = r#"export type PickStateKind = PickState["kind"];"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct AskedPlace {
    pub(crate) group: AskedFiles,
    pub(crate) index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickTaken {
    Chosen(AskedPlace),
    ContentToRead(PickId),
}

#[derive(Default)]
pub(crate) struct PickScreen<'a> {
    groups: Vec<AskedGroup<'a>>,
    chosen: BTreeSet<AskedPlace>,
    shown: Vec<ShownPick>,
    picks: u32,
    every_group_asked: bool,
}

impl<'a> PickScreen<'a> {
    pub(crate) fn ask(&mut self, group: AskedGroup<'a>) {
        self.groups.push(group);
    }

    pub(crate) fn mark_every_group_asked(&mut self) {
        self.every_group_asked = true;
    }

    pub(crate) fn every_file_chosen(&self) -> bool {
        self.every_group_asked && self.asked().all(|(place, _)| self.chosen.contains(&place))
    }

    /// The report of the groups asked so far, or `None` before the first group is asked.
    pub(crate) fn progress(&self) -> Option<Progress<'_>> {
        (!self.groups.is_empty()).then(|| Progress::ChoosingFiles {
            groups: self
                .groups
                .iter()
                .map(|group| AskedGroupReport {
                    asked: group.kind,
                    files: group
                        .files
                        .iter()
                        .enumerate()
                        .map(|(index, file)| {
                            let place = AskedPlace {
                                group: group.kind,
                                index,
                            };
                            AwaitedFile {
                                file,
                                state: self.awaited_state(place, file.size.0),
                            }
                        })
                        .collect(),
                })
                .collect(),
            picks: &self.shown,
        })
    }

    pub(crate) fn open_dialog(&mut self) {
        self.shown
            .retain(|shown| matches!(shown.state, PickState::Checking { .. }));
    }

    pub(crate) fn take(&mut self, name: String, len: u64) -> Option<PickTaken> {
        if self.is_checking(&name, len) {
            return None;
        }
        let asked: Vec<AskedPlace> = self.asked_of_size(len).map(|(place, _)| place).collect();
        match (asked.as_slice(), self.open_of_size(len).len()) {
            ([], _) => {
                self.refuse(name, PickRefusal::NoAskedFileOfSize { len });
                None
            }
            (_, 0) => None,
            (&[only], _) if self.every_group_asked && only.group.known_by_size() => {
                self.choose(only).map(PickTaken::Chosen)
            }
            _ => Some(PickTaken::ContentToRead(
                self.show(name, PickState::Checking { len }),
            )),
        }
    }

    pub(crate) fn refuse(&mut self, name: String, refusal: PickRefusal) {
        let _refused: PickId = self.show(name, PickState::Refused { refusal });
    }

    pub(crate) fn end_check(&mut self, pick: PickId, content: PickedContent) -> Option<AskedPlace> {
        let (entry, len) = self
            .shown
            .iter()
            .enumerate()
            .find_map(|(entry, shown)| match shown.state {
                PickState::Checking { len } if shown.pick == pick => Some((entry, len)),
                PickState::Checking { .. } | PickState::Refused { .. } => None,
            })
            .expect("a pick stays listed as being checked while its content is read");
        let refusal = match content {
            PickedContent::Read { sha256 } => {
                if let Some(place) = self.asked_of_content(len, sha256) {
                    let _recognized: ShownPick = self.shown.remove(entry);
                    return self.choose(place);
                }
                self.refusal_of_content(len)
            }
            PickedContent::Unreadable { fault } => Some(PickRefusal::Unreadable(fault)),
        };
        match refusal {
            Some(refusal) => self.shown[entry].state = PickState::Refused { refusal },
            None => {
                let _matches_only_chosen_files: ShownPick = self.shown.remove(entry);
            }
        }
        None
    }

    fn is_checking(&self, name: &str, len: u64) -> bool {
        self.shown.iter().any(|shown| {
            shown.name == name
                && matches!(shown.state, PickState::Checking { len: checked } if checked == len)
        })
    }

    fn show(&mut self, name: String, state: PickState) -> PickId {
        let pick = PickId(self.picks);
        self.picks += 1;
        self.shown.push(ShownPick { pick, name, state });
        pick
    }

    fn choose(&mut self, place: AskedPlace) -> Option<AskedPlace> {
        self.chosen.insert(place).then_some(place)
    }

    fn awaited_state(&self, place: AskedPlace, len: u64) -> AwaitedFileState {
        if self.chosen.contains(&place) {
            return AwaitedFileState::Chosen;
        }
        NonEmpty::collect_from(
            self.shown
                .iter()
                .filter(|shown| matches!(shown.state, PickState::Checking { len: checked } if checked == len))
                .map(|shown| shown.pick),
        )
        .map_or(AwaitedFileState::Open, |picks| AwaitedFileState::Checking { picks })
    }

    fn asked(&self) -> impl Iterator<Item = (AskedPlace, &AskedFile<'a>)> {
        self.groups.iter().flat_map(|group| {
            group.files.iter().enumerate().map(|(index, file)| {
                let place = AskedPlace {
                    group: group.kind,
                    index,
                };
                (place, file)
            })
        })
    }

    fn asked_of_size(&self, len: u64) -> impl Iterator<Item = (AskedPlace, &AskedFile<'a>)> {
        self.asked().filter(move |(_, file)| file.size.0 == len)
    }

    fn open_of_size(&self, len: u64) -> Vec<&AskedFile<'a>> {
        self.asked_of_size(len)
            .filter(|(place, _)| !self.chosen.contains(place))
            .map(|(_, file)| file)
            .collect()
    }

    fn asked_of_content(&self, len: u64, found: Sha256Digest) -> Option<AskedPlace> {
        self.asked_of_size(len)
            .find(|(_, file)| file.sha256 == found)
            .map(|(place, _)| place)
    }

    fn refusal_of_content(&self, len: u64) -> Option<PickRefusal> {
        match self.open_of_size(len).as_slice() {
            [] => None,
            [only] => Some(PickRefusal::ContentDiffers {
                asked: only.file_name.to_owned(),
            }),
            _ => Some(PickRefusal::ContentMatchesNoneOfSize { len }),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::pick_refusal::PickReadFault;
    use crate::shown_size::ShownSize;

    fn file(file_name: &'static str, size: u64) -> AskedFile<'static> {
        AskedFile {
            file_name,
            address: file_name,
            sha256: Sha256Digest::of(file_name.as_bytes()),
            size: ShownSize(size),
        }
    }

    fn screen_asking(
        release: &[AskedFile<'static>],
        firmware: &[AskedFile<'static>],
    ) -> PickScreen<'static> {
        let mut screen = PickScreen::default();
        let groups = [
            (AskedFiles::ReleaseFiles, release),
            (AskedFiles::StockFirmware, firmware),
        ];
        for (kind, files) in groups.into_iter().filter(|(_, files)| !files.is_empty()) {
            screen.ask(AskedGroup {
                kind,
                files: files.to_vec(),
            });
        }
        screen.mark_every_group_asked();
        screen
    }

    fn release_place(index: usize) -> AskedPlace {
        AskedPlace {
            group: AskedFiles::ReleaseFiles,
            index,
        }
    }

    fn firmware_place(index: usize) -> AskedPlace {
        AskedPlace {
            group: AskedFiles::StockFirmware,
            index,
        }
    }

    fn content_of(file_name: &str) -> PickedContent {
        PickedContent::Read {
            sha256: Sha256Digest::of(file_name.as_bytes()),
        }
    }

    fn shown(screen: &PickScreen<'_>) -> Value {
        serde_json::to_value(screen.progress().expect("a group is asked")).unwrap()["picks"].take()
    }

    fn awaited_states(screen: &PickScreen<'_>) -> Value {
        let progress = serde_json::to_value(screen.progress().expect("a group is asked")).unwrap();
        progress["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| {
                let states = group["files"].as_array().unwrap().iter();
                json!([
                    group["asked"],
                    states.map(|file| &file["state"]).collect::<Vec<_>>()
                ])
            })
            .collect()
    }

    fn content_to_read(taken: Option<PickTaken>) -> PickId {
        let Some(PickTaken::ContentToRead(pick)) = taken else {
            panic!("the pick needs its content read, not {taken:?}");
        };
        pick
    }

    #[test]
    fn one_dialog_chooses_files_of_both_groups_and_each_pick_fills_the_place_of_its_group() {
        let (release, firmware) = (
            [file("vendor.img.zst", 10)],
            [file("logical.7z", 20), file("firmware.7z", 30)],
        );
        let mut screen = screen_asking(&release, &firmware);

        screen.open_dialog();
        let vendor = content_to_read(screen.take("vendor.img.zst".to_owned(), 10));
        assert_eq!(
            screen.take("firmware.7z".to_owned(), 30),
            Some(PickTaken::Chosen(firmware_place(1)))
        );
        assert_eq!(
            screen.take("logical.7z".to_owned(), 20),
            Some(PickTaken::Chosen(firmware_place(0)))
        );
        assert_eq!(
            shown(&screen),
            json!([{ "pick": 0, "name": "vendor.img.zst", "state": { "kind": "checking" } }])
        );
        assert!(!screen.every_file_chosen());
        assert_eq!(
            screen.end_check(vendor, content_of("vendor.img.zst")),
            Some(release_place(0))
        );
        assert_eq!(shown(&screen), json!([]));
        assert!(screen.every_file_chosen());
    }

    #[test]
    fn a_firmware_part_is_known_by_size_only_when_no_other_asked_file_of_any_group_has_its_size() {
        let (release, firmware) = (
            [file("vendor.img.zst", 20)],
            [file("logical.7z", 20), file("firmware.7z", 30)],
        );
        let mut screen = screen_asking(&release, &firmware);

        let logical = content_to_read(screen.take("logical.7z".to_owned(), 20));
        assert_eq!(
            screen.take("firmware.7z".to_owned(), 30),
            Some(PickTaken::Chosen(firmware_place(1)))
        );
        assert_eq!(
            screen.end_check(logical, content_of("logical.7z")),
            Some(firmware_place(0))
        );
    }

    #[test]
    fn a_wrong_pick_shows_its_refusal_and_the_other_picks_of_its_dialog_are_chosen() {
        let (release, firmware) = ([file("vendor.img.zst", 10)], [file("firmware.7z", 30)]);
        let mut screen = screen_asking(&release, &firmware);

        assert_eq!(screen.take("notes.txt".to_owned(), 5), None);
        let other = content_to_read(screen.take("other.img.zst".to_owned(), 10));
        assert_eq!(
            screen.take("firmware.7z".to_owned(), 30),
            Some(PickTaken::Chosen(firmware_place(0)))
        );
        assert_eq!(screen.end_check(other, content_of("other")), None);

        assert_eq!(
            shown(&screen),
            json!([
                {
                    "pick": 0,
                    "name": "notes.txt",
                    "state": { "kind": "refused", "refusal": {
                        "cause": "This file is none of the files above. It has 5 bytes, and none of them has that size.",
                        "nextStep": "Choose the files you downloaded from the links above.",
                    } },
                },
                {
                    "pick": 1,
                    "name": "other.img.zst",
                    "state": { "kind": "refused", "refusal": {
                        "cause": "This file has the size of vendor.img.zst, but its content is different.",
                        "nextStep": "Download vendor.img.zst again from its link above, then choose the new file.",
                    } },
                },
            ])
        );
        assert!(!screen.every_file_chosen());
    }

    #[test]
    fn a_pick_whose_content_matches_none_of_several_files_of_its_size_names_the_size() {
        let release = [
            file("vendor.img.zst", 643_000_000),
            file("odm.img.zst", 643_000_000),
        ];
        let mut screen = screen_asking(&release, &[]);

        let other = content_to_read(screen.take("other.img.zst".to_owned(), 643_000_000));
        assert_eq!(screen.end_check(other, content_of("other")), None);

        assert_eq!(
            shown(&screen)[0]["state"]["refusal"],
            json!({
                "cause": "This file is 643\u{a0}MB, like several files above, but its content matches none of them.",
                "nextStep": "Download again each file of 643\u{a0}MB that still has a link above, then choose the new files.",
            })
        );
    }

    #[test]
    fn an_unreadable_pick_becomes_a_refusal_that_asks_to_choose_it_again() {
        let release = [file("vendor.img.zst", 10)];
        let mut screen = screen_asking(&release, &[]);
        let fault = || {
            PickReadFault::of_fixable(&byte_io::SourceError::Host {
                name: "NotReadableError".to_owned(),
                message: "The file could not be read.".to_owned(),
            })
            .expect("a file the browser cannot read can be chosen again")
        };

        let vendor = content_to_read(screen.take("vendor.img.zst".to_owned(), 10));
        screen.refuse(
            "system.img.zst".to_owned(),
            PickRefusal::Unreadable(fault()),
        );
        assert_eq!(
            screen.end_check(vendor, PickedContent::Unreadable { fault: fault() }),
            None
        );

        let failure = json!({
            "cause": "The browser could not read this file: NotReadableError: The file could not be read.",
            "nextStep": "Choose this file again in the file dialog.",
        });
        assert_eq!(
            shown(&screen),
            json!([
                { "pick": 0, "name": "vendor.img.zst", "state": { "kind": "refused", "refusal": failure } },
                { "pick": 1, "name": "system.img.zst", "state": { "kind": "refused", "refusal": failure } },
            ])
        );
    }

    #[test]
    fn a_pick_of_the_size_of_only_chosen_files_is_dropped_without_a_refusal() {
        let firmware = [file("logical.7z", 20)];
        let mut screen = screen_asking(&[], &firmware);

        assert_eq!(
            screen.take("logical.7z".to_owned(), 20),
            Some(PickTaken::Chosen(firmware_place(0)))
        );
        assert_eq!(screen.take("copy of logical.7z".to_owned(), 20), None);

        assert_eq!(shown(&screen), json!([]));
    }

    #[test]
    fn a_pick_whose_content_differs_is_refused_against_the_files_of_its_size_not_chosen_yet() {
        let release = [file("vendor.img.zst", 10), file("odm.img.zst", 10)];
        let mut screen = screen_asking(&release, &[]);

        let vendor = content_to_read(screen.take("vendor.img.zst".to_owned(), 10));
        assert_eq!(
            screen.end_check(vendor, content_of("vendor.img.zst")),
            Some(release_place(0))
        );
        let other = content_to_read(screen.take("other.img.zst".to_owned(), 10));
        assert_eq!(screen.end_check(other, content_of("other")), None);

        assert_eq!(
            shown(&screen)[0]["state"]["refusal"]["cause"],
            "This file has the size of odm.img.zst, but its content is different."
        );
    }

    #[test]
    fn a_pick_whose_content_is_a_file_already_chosen_is_dropped_without_a_refusal() {
        let release = [file("vendor.img.zst", 10), file("odm.img.zst", 10)];
        let mut screen = screen_asking(&release, &[]);

        let vendor = content_to_read(screen.take("vendor.img.zst".to_owned(), 10));
        assert_eq!(
            screen.end_check(vendor, content_of("vendor.img.zst")),
            Some(release_place(0))
        );
        let copy = content_to_read(screen.take("copy of vendor.img.zst".to_owned(), 10));
        assert_eq!(screen.end_check(copy, content_of("vendor.img.zst")), None);

        assert_eq!(shown(&screen), json!([]));
    }

    #[test]
    fn the_next_dialog_clears_the_refusals_and_keeps_the_picks_still_being_checked() {
        let (release, firmware) = ([file("vendor.img.zst", 10)], [file("firmware.7z", 30)]);
        let mut screen = screen_asking(&release, &firmware);

        screen.open_dialog();
        assert_eq!(screen.take("notes.txt".to_owned(), 5), None);
        let _vendor = content_to_read(screen.take("vendor.img.zst".to_owned(), 10));
        screen.open_dialog();

        assert_eq!(
            shown(&screen),
            json!([{ "pick": 1, "name": "vendor.img.zst", "state": { "kind": "checking" } }])
        );
    }

    #[test]
    fn a_pick_with_the_name_and_size_of_a_pick_being_checked_is_ignored() {
        let release = [file("vendor.img.zst", 10)];
        let mut screen = screen_asking(&release, &[]);

        let _vendor = content_to_read(screen.take("vendor.img.zst".to_owned(), 10));
        screen.open_dialog();

        assert_eq!(screen.take("vendor.img.zst".to_owned(), 10), None);
        assert_eq!(shown(&screen).as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn a_group_asked_later_joins_the_screen_beside_the_files_already_chosen() {
        let mut screen = PickScreen::default();
        assert!(screen.progress().is_none());

        screen.ask(AskedGroup {
            kind: AskedFiles::StockFirmware,
            files: vec![file("firmware.7z", 30)],
        });
        let firmware = content_to_read(screen.take("firmware.7z".to_owned(), 30));
        assert_eq!(
            screen.end_check(firmware, content_of("firmware.7z")),
            Some(firmware_place(0))
        );
        assert!(!screen.every_file_chosen());

        screen.ask(AskedGroup {
            kind: AskedFiles::ReleaseFiles,
            files: vec![file("vendor.img.zst", 10)],
        });
        screen.mark_every_group_asked();
        assert!(!screen.every_file_chosen());
        assert_eq!(
            awaited_states(&screen),
            json!([
                ["stock_firmware", [{ "kind": "chosen" }]],
                ["release_files", [{ "kind": "open" }]],
            ])
        );
        let vendor = content_to_read(screen.take("vendor.img.zst".to_owned(), 10));
        assert_eq!(
            screen.end_check(vendor, content_of("vendor.img.zst")),
            Some(release_place(0))
        );
        assert!(screen.every_file_chosen());
    }

    #[test]
    fn a_firmware_part_is_read_while_a_group_with_a_file_of_its_size_may_still_be_asked() {
        let mut screen = PickScreen::default();
        screen.ask(AskedGroup {
            kind: AskedFiles::StockFirmware,
            files: vec![file("logical.7z", 20)],
        });
        let vendor = content_to_read(screen.take("vendor.img.zst".to_owned(), 20));

        screen.ask(AskedGroup {
            kind: AskedFiles::ReleaseFiles,
            files: vec![file("vendor.img.zst", 20)],
        });
        screen.mark_every_group_asked();
        assert_eq!(
            screen.end_check(vendor, content_of("vendor.img.zst")),
            Some(release_place(0))
        );
        let logical = content_to_read(screen.take("logical.7z".to_owned(), 20));
        assert_eq!(
            screen.end_check(logical, content_of("logical.7z")),
            Some(firmware_place(0))
        );
        assert!(screen.every_file_chosen());
    }

    #[test]
    fn each_open_file_of_the_size_of_a_pick_under_check_lists_that_pick() {
        let firmware = [
            file("logical.7z.001", 2_098),
            file("logical.7z.002", 2_098),
            file("logical.7z.003", 551),
            file("firmware.7z", 89),
        ];
        let mut screen = screen_asking(&[], &firmware);

        let first = content_to_read(screen.take("logical.7z.001".to_owned(), 2_098));
        let second = content_to_read(screen.take("logical.7z.002".to_owned(), 2_098));
        let _third = screen.take("logical.7z.003".to_owned(), 551);
        assert_eq!(
            awaited_states(&screen),
            json!([
                ["stock_firmware", [
                    { "kind": "checking", "picks": [first, second] },
                    { "kind": "checking", "picks": [first, second] },
                    { "kind": "chosen" },
                    { "kind": "open" },
                ]],
            ])
        );

        assert_eq!(
            screen.end_check(second, content_of("logical.7z.001")),
            Some(firmware_place(0))
        );
        assert_eq!(
            awaited_states(&screen)[0][1],
            json!([
                { "kind": "chosen" },
                { "kind": "checking", "picks": [first] },
                { "kind": "chosen" },
                { "kind": "open" },
            ])
        );
    }
}
