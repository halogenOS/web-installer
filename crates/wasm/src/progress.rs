// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use release::{GitRepository, Image, PartitionName, Release, Source, Step, StockPackage};
use serde::Serialize;
use tsify::Tsify;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::build_step::BuildStep;
use crate::images_for::ImagesFor;
use crate::non_empty::NonEmpty;
use crate::page_failure::InstallFailure;
use crate::phone_check_report::PhoneCheck;
use crate::pick_screen::{PickId, ShownPick};
use crate::picked_files::{AskedFile, AskedFiles};

#[derive(Debug, Serialize, Tsify)]
#[serde(
    tag = "stage",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Progress<'a> {
    Connecting,
    /// The phone that the person chose reached the run, which opens it.
    OpeningPhone,
    Checking,
    PhoneChecked(PhoneCheck<'a>),
    PhoneRefused {
        failure: InstallFailure,
        /// The install may have run on the phone before the phone left the run, so the phone may
        /// show its result.
        phone_may_show_install_result: bool,
    },
    ReadingRelease,
    ReleaseRead(InstallPlan<'a>),
    ChoosingFiles {
        groups: Vec<AskedGroupReport<'a>>,
        picks: &'a [ShownPick],
    },
    CheckingPickedFile {
        pick: PickId,
        done: u64,
        total: u64,
    },
    PickedFilesAccepted,
    FetchingStockFirmware(BlockDownload),
    StockFirmwareChecked,
    StockFirmwareBlockChecked(BlockDownload),
    UnpackingStockImage {
        partition: &'a str,
        done: u64,
        total: u64,
    },
    FetchingImages {
        done: u64,
        total: u64,
    },
    FetchedImagesChecked,
    ReadingStockFiles {
        partition: &'a str,
        done: u64,
        total: u64,
    },
    FetchingFiles {
        partition: &'a str,
        done: u64,
        total: u64,
    },
    Building {
        partition: &'a str,
        done: u64,
        total: u64,
    },
    ImageChecked {
        partition: &'a str,
    },
    Waiting {
        step: BuildStep<'a>,
        awaited: Option<BuildStep<'a>>,
    },
    Installing {
        index: usize,
        count: usize,
        step: &'a Step,
    },
    Sending {
        done: u64,
        total: u64,
    },
    Done {
        reboot_unconfirmed: Option<String>,
        /// The failure to delete stored files of an earlier run that the release does not use.
        files_kept: Option<InstallFailure>,
    },
    WritingPackage {
        done: u64,
        total: u64,
    },
    PackageSaved {
        /// The failure to delete stored files of an earlier run that the release does not use.
        files_kept: Option<InstallFailure>,
    },
    SendingPackage {
        done: u64,
        total: u64,
    },
    SideloadEnded {
        /// The failure to delete stored files of an earlier run that the release does not use.
        files_kept: Option<InstallFailure>,
    },
}

#[wasm_bindgen(typescript_custom_section)]
const STAGE_DECLARATION: &str = r#"export type Stage = Progress["stage"];"#;

impl Progress<'_> {
    pub(crate) fn to_page_value(&self) -> JsValue {
        serde_wasm_bindgen::to_value(self).expect("every number of a report is below 2^53")
    }
}

#[derive(Clone, Copy, Debug, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BlockDownload {
    pub(crate) downloaded: u64,
    pub(crate) block: u64,
    pub(crate) read_from: BlockEdge,
}

#[derive(Clone, Copy, Debug, Serialize, Tsify)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BlockEdge {
    Start,
    End,
}

#[derive(Debug, Serialize, Tsify)]
pub(crate) struct AskedGroupReport<'a> {
    pub(crate) asked: AskedFiles,
    pub(crate) files: Vec<AwaitedFile<'a>>,
}

#[derive(Debug, Serialize, Tsify)]
pub(crate) struct AwaitedFile<'a> {
    pub(crate) file: &'a AskedFile<'a>,
    pub(crate) state: AwaitedFileState,
}

#[derive(Debug, PartialEq, Eq, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum AwaitedFileState {
    Open,
    /// The picks under check of the size of the file, each of which may turn out to be it.
    Checking {
        picks: NonEmpty<PickId>,
    },
    Chosen,
}

#[wasm_bindgen(typescript_custom_section)]
const AWAITED_FILE_STATE_KIND_DECLARATION: &str =
    r#"export type AwaitedFileStateKind = AwaitedFileState["kind"];"#;

#[derive(Debug, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InstallPlan<'a> {
    device: &'a str,
    build: &'a str,
    shipped: Vec<&'a str>,
    built: Vec<&'a str>,
    sources: Vec<&'a GitRepository>,
    stock_files: Vec<&'a StockPackage>,
    install: Vec<&'a Step>,
}

impl<'a> InstallPlan<'a> {
    pub(crate) fn of(release: &'a Release, run: ImagesFor, install: Vec<&'a Step>) -> Self {
        let parts = release.parts();
        let names = |images: Vec<(&'a PartitionName, &'a Image)>| {
            images
                .into_iter()
                .map(|(partition, _)| partition.as_str())
                .collect()
        };
        let (built, shipped) = run
            .images(release)
            .into_iter()
            .partition(|(_, image)| matches!(image, Image::Built(_)));
        Self {
            device: parts.device.as_str(),
            build: parts.build.as_str(),
            shipped: names(shipped),
            built: names(built),
            sources: parts.sources.iter().filter_map(Source::git).collect(),
            stock_files: parts
                .sources
                .iter()
                .flat_map(Source::stock_packages)
                .collect(),
            install,
        }
    }
}

#[derive(Default)]
pub(crate) struct ShownPercent(Option<u64>);

impl ShownPercent {
    pub(crate) fn advances_to(&mut self, done: u64, total: u64) -> bool {
        let percent = Some(done * 100 / total.max(1));
        let advanced = self.0 != percent;
        self.0 = percent;
        advanced
    }
}
