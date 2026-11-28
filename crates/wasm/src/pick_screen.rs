// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use tsify::Tsify;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::pick_refusal::PickRefusal;
use crate::picked_files::{AskedFile, AskedFiles, AskedGroup, PickedContent};
use crate::progress::{AskedGroupReport, AwaitedFile, Progress};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AskedPlace {
    pub(crate) group: AskedFiles,
    pub(crate) index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickTaken {
    Chosen(AskedPlace),
    ContentToRead(PickId),
}

pub(crate) struct PickScreen<'g> {
    groups: &'g [AskedGroup<'g>],
    asked: Vec<(AskedPlace, &'g AskedFile<'g>)>,
    chosen: Vec<bool>,
    shown: Vec<ShownPick>,
    picks: u32,
}

impl<'g> PickScreen<'g> {
    pub(crate) fn new(groups: &'g [AskedGroup<'g>]) -> Self {
        let asked: Vec<_> = groups
            .iter()
            .flat_map(|group| {
                group.files.iter().enumerate().map(|(index, file)| {
                    let place = AskedPlace {
                        group: group.kind,
                        index,
                    };
                    (place, file)
                })
            })
            .collect();
        Self {
            groups,
            chosen: vec![false; asked.len()],
            asked,
            shown: Vec::new(),
            picks: 0,
        }
    }

    pub(crate) fn every_file_chosen(&self) -> bool {
        !self.chosen.contains(&false)
    }

    pub(crate) fn progress(&self) -> Progress<'_> {
        let mut chosen = self.chosen.iter();
        Progress::ChoosingFiles {
            groups: self
                .groups
                .iter()
                .map(|group| AskedGroupReport {
                    asked: group.kind,
                    files: group
                        .files
                        .iter()
                        .zip(chosen.by_ref())
                        .map(|(file, &picked)| AwaitedFile { file, picked })
                        .collect(),
                })
                .collect(),
            picks: &self.shown,
        }
    }

    pub(crate) fn open_dialog(&mut self) {
        self.shown
            .retain(|shown| matches!(shown.state, PickState::Checking { .. }));
    }

    pub(crate) fn take(&mut self, name: String, len: u64) -> Option<PickTaken> {
        if self.is_checking(&name, len) {
            return None;
        }
        match (
            self.asked_of_size(len).as_slice(),
            self.open_of_size(len).as_slice(),
        ) {
            ([], _) => {
                self.refuse(name, PickRefusal::NoAskedFileOfSize { len });
                None
            }
            (_, []) => None,
            (&[only], _) if self.asked[only].0.group.known_by_size() => {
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
                if let Some(index) = self.asked_of_content(len, sha256) {
                    let _recognized: ShownPick = self.shown.remove(entry);
                    return self.choose(index);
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

    fn choose(&mut self, index: usize) -> Option<AskedPlace> {
        let chosen_before = std::mem::replace(&mut self.chosen[index], true);
        (!chosen_before).then_some(self.asked[index].0)
    }

    fn asked_of_size(&self, len: u64) -> Vec<usize> {
        self.asked
            .iter()
            .enumerate()
            .filter(|(_, (_, file))| file.size.0 == len)
            .map(|(index, _)| index)
            .collect()
    }

    fn open_of_size(&self, len: u64) -> Vec<usize> {
        self.asked_of_size(len)
            .into_iter()
            .filter(|&index| !self.chosen[index])
            .collect()
    }

    fn asked_of_content(&self, len: u64, found: Sha256Digest) -> Option<usize> {
        self.asked_of_size(len)
            .into_iter()
            .find(|&index| self.asked[index].1.sha256 == found)
    }

    fn refusal_of_content(&self, len: u64) -> Option<PickRefusal> {
        match self.open_of_size(len).as_slice() {
            [] => None,
            &[only] => Some(PickRefusal::ContentDiffers {
                asked: self.asked[only].1.file_name.to_owned(),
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

    fn groups<'a>(
        release: &'a [AskedFile<'a>],
        firmware: &'a [AskedFile<'a>],
    ) -> [AskedGroup<'a>; 2] {
        [
            AskedGroup {
                kind: AskedFiles::ReleaseFiles,
                files: release,
            },
            AskedGroup {
                kind: AskedFiles::StockFirmware,
                files: firmware,
            },
        ]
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
        serde_json::to_value(screen.progress()).unwrap()["picks"].take()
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
        let groups = groups(&release, &firmware);
        let mut screen = PickScreen::new(&groups);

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
        let groups = groups(&release, &firmware);
        let mut screen = PickScreen::new(&groups);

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
        let groups = groups(&release, &firmware);
        let mut screen = PickScreen::new(&groups);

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
        let groups = groups(&release, &[]);
        let mut screen = PickScreen::new(&groups);

        let other = content_to_read(screen.take("other.img.zst".to_owned(), 643_000_000));
        assert_eq!(screen.end_check(other, content_of("other")), None);

        assert_eq!(
            shown(&screen)[0]["state"]["refusal"],
            json!({
                "cause": "This file is 643 MB, like several files above, but its content matches none of them.",
                "nextStep": "Download again each file of 643 MB that still has a link above, then choose the new files.",
            })
        );
    }

    #[test]
    fn an_unreadable_pick_becomes_a_refusal_that_asks_to_choose_it_again() {
        let release = [file("vendor.img.zst", 10)];
        let groups = groups(&release, &[]);
        let mut screen = PickScreen::new(&groups);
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
        let groups = groups(&[], &firmware);
        let mut screen = PickScreen::new(&groups);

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
        let groups = groups(&release, &[]);
        let mut screen = PickScreen::new(&groups);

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
        let groups = groups(&release, &[]);
        let mut screen = PickScreen::new(&groups);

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
        let groups = groups(&release, &firmware);
        let mut screen = PickScreen::new(&groups);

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
        let groups = groups(&release, &[]);
        let mut screen = PickScreen::new(&groups);

        let _vendor = content_to_read(screen.take("vendor.img.zst".to_owned(), 10));
        screen.open_dialog();

        assert_eq!(screen.take("vendor.img.zst".to_owned(), 10), None);
        assert_eq!(shown(&screen).as_array().map(Vec::len), Some(1));
    }
}
