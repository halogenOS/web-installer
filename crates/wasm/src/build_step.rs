// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum BuildStep<'a> {
    ReleaseFiles,
    StockFirmware,
    ReadyMadeImages,
    Image { partition: &'a str },
    SharedStoreRemoval,
    Zip,
}
