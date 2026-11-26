// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use serde::Serialize;
use tsify::Tsify;
use wasm_bindgen::prelude::wasm_bindgen;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum BuildStep<'a> {
    ReleaseFiles,
    StockFirmware,
    ReadyMadeImages,
    Image { partition: &'a str },
    SharedStoreRemoval,
    Zip,
}

#[wasm_bindgen(typescript_custom_section)]
const BUILD_STEP_KIND_DECLARATION: &str = r#"export type BuildStepKind = BuildStep["kind"];"#;
