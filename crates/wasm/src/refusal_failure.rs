// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt::Display;

use failure_text::cause_sentence;
use serde::Serialize;
use tsify::Tsify;
use wasm_bindgen::prelude::wasm_bindgen;

/// Why the run refused the phone that the person connected, and what the person can do next.
#[derive(Debug, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RefusalFailure {
    cause: String,
    next_step: RefusalNextStep,
}

impl RefusalFailure {
    pub(crate) fn new(cause: impl Display, next_step: RefusalNextStep) -> Self {
        Self {
            cause: cause_sentence(cause),
            next_step,
        }
    }
}

/// What the person can do after a refused phone.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum RefusalNextStep {
    Text {
        text: &'static str,
    },
    /// The release installs only from its zip in the recovery of the phone. The page words this
    /// step with the name that it shows for the zip way.
    UseZip,
}

#[wasm_bindgen(typescript_custom_section)]
const REFUSAL_NEXT_STEP_KIND_DECLARATION: &str =
    r#"export type RefusalNextStepKind = RefusalNextStep["kind"];"#;

impl From<&'static str> for RefusalNextStep {
    fn from(text: &'static str) -> Self {
        Self::Text { text }
    }
}
