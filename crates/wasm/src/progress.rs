// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use fastboot::{InstallStep, InstallSteps};
use release::{
    FlashSlot, GitRepository, Image, PartitionName, Release, Source, Step, StockPackage,
};
use serde::Serialize;
use tsify::Tsify;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::build_step::BuildStep;
use crate::built_images::reads_stock_files;
use crate::images_for::ImagesFor;
use crate::non_empty::NonEmpty;
use crate::page_failure::InstallFailure;
use crate::phone_check_report::PhoneCheck;
use crate::pick_screen::{PickId, ShownPick};
use crate::picked_files::{AskedFile, AskedFiles};
use crate::refusal_failure::RefusalFailure;
use crate::run_starts_walk::StockFilesSought;
use crate::stock_files::StockFilesCopied;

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
    PhoneRestarting {
        into: PhoneMode,
    },
    PhoneChecked(PhoneCheck<'a>),
    PhoneRefused {
        failure: RefusalFailure,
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
    SeekingStockFiles(StockFilesSought),
    ReadingStockFiles(StockFilesCopied),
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
        step: PlanStep<'a>,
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
#[serde(rename_all = "snake_case")]
pub(crate) enum PhoneMode {
    FastbootMode,
    Fastbootd,
}

impl From<fastboot::PhoneMode> for PhoneMode {
    fn from(mode: fastboot::PhoneMode) -> Self {
        match mode {
            fastboot::PhoneMode::FastbootMode => Self::FastbootMode,
            fastboot::PhoneMode::Fastbootd => Self::Fastbootd,
        }
    }
}

/// A step of the release that the install runs on the phone.
#[derive(Clone, Copy, Debug, Serialize, Tsify)]
#[serde(tag = "step", rename_all = "snake_case")]
pub(crate) enum PlanStep<'a> {
    Flash {
        partition: &'a str,
        logical: bool,
        slot: &'a FlashSlot,
    },
    UpdateSuper {
        super_device: &'a str,
    },
}

#[wasm_bindgen(typescript_custom_section)]
const PLAN_STEP_KIND_DECLARATION: &str = r#"export type PlanStepKind = PlanStep["step"];"#;

impl<'a> From<InstallStep<'a>> for PlanStep<'a> {
    fn from(step: InstallStep<'a>) -> Self {
        match step {
            InstallStep::Flash {
                partition,
                logical,
                slot,
            } => Self::Flash {
                partition: partition.as_str(),
                logical,
                slot,
            },
            InstallStep::UpdateSuper { super_device } => Self::UpdateSuper {
                super_device: super_device.as_str(),
            },
        }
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
    /// The built images that read files of the stock firmware.
    with_stock_files: Vec<&'a str>,
    sources: Vec<&'a GitRepository>,
    stock_files: Vec<&'a StockPackage>,
    /// The steps that the install runs on the phone.
    install: Vec<PlanStep<'a>>,
    /// The install list of the release erases a partition when the phone is wiped.
    erases_on_wipe: bool,
}

impl<'a> InstallPlan<'a> {
    pub(crate) fn of_install(steps: &InstallSteps<'a>) -> Self {
        Self::of(
            steps.release(),
            ImagesFor::Install,
            steps.steps().iter().copied().map(PlanStep::from).collect(),
        )
    }

    pub(crate) fn of_package(release: &'a Release) -> Self {
        Self::of(release, ImagesFor::Package, Vec::new())
    }

    fn of(release: &'a Release, run: ImagesFor, install: Vec<PlanStep<'a>>) -> Self {
        let parts = release.parts();
        let names = |images: Vec<(&'a PartitionName, &'a Image)>| {
            images
                .into_iter()
                .map(|(partition, _)| partition.as_str())
                .collect()
        };
        let (built, shipped): (Vec<_>, _) = run
            .images(release)
            .into_iter()
            .partition(|(_, image)| matches!(image, Image::Built(_)));
        let with_stock_files = built
            .iter()
            .filter(|(_, image)| image.built().is_some_and(reads_stock_files))
            .map(|(partition, _)| partition.as_str())
            .collect();
        Self {
            device: parts.device.as_str(),
            build: parts.build.as_str(),
            shipped: names(shipped),
            built: names(built),
            with_stock_files,
            sources: parts.sources.iter().filter_map(Source::git).collect(),
            stock_files: parts
                .sources
                .iter()
                .flat_map(Source::stock_packages)
                .collect(),
            install,
            erases_on_wipe: parts
                .install
                .iter()
                .any(|step| matches!(step, Step::Erase { if_wipe: true, .. })),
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

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn release_with(install: &str) -> Release {
        Release::from_json(&format!(
            r#"{{
                "format": 1,
                "device": "spacewar",
                "build": "build",
                "requirements": [{{"variable": "product", "values": ["Spacewar"]}}],
                "sources": [],
                "images": {{
                    "boot": {{"kind": "shipped", "sha256": "{DIGEST}", "size": 1}},
                    "userdata": {{"kind": "shipped", "sha256": "{DIGEST}", "size": 1}}
                }},
                "install": [{install}],
                "package": {{
                    "facts": {{
                        "build": {{
                            "device": "Spacewar",
                            "fingerprint": "fingerprint",
                            "incremental": "1",
                            "sdk_level": 37,
                            "security_patch_level": "2026-11-01",
                            "timestamp": 1
                        }},
                        "ota_certificate": "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n"
                    }},
                    "partitions": {{"boot": []}},
                    "payload_crc32": 0,
                    "signatures": {{"metadata": "AA==", "payload": "AA==", "whole_file": "AA=="}},
                    "sha256": "{DIGEST}",
                    "size": 1
                }}
            }}"#
        ))
        .unwrap()
    }

    const FLASH_BOOT: &str = r#"{"step": "flash", "partition": "boot", "logical": false}"#;

    #[test]
    fn a_release_that_erases_userdata_on_a_wipe_erases_on_wipe() {
        let release = release_with(&format!(
            r#"{FLASH_BOOT}, {{"step": "erase", "partition": "userdata", "if_wipe": true}}"#
        ));
        assert!(InstallPlan::of_package(&release).erases_on_wipe);
    }

    #[test]
    fn a_release_whose_erase_does_not_wait_for_a_wipe_does_not_erase_on_wipe() {
        let release = release_with(&format!(
            r#"{FLASH_BOOT}, {{"step": "erase", "partition": "userdata", "if_wipe": false}}"#
        ));
        assert!(!InstallPlan::of_package(&release).erases_on_wipe);
    }

    #[test]
    fn a_release_without_an_erase_does_not_erase_on_wipe() {
        let release = release_with(FLASH_BOOT);
        assert!(!InstallPlan::of_package(&release).erases_on_wipe);
    }
}
