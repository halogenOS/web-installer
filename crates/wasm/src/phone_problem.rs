// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use fastboot::PhoneReturn;
use js_sys::Promise;
use serde::Deserialize;
use tsify::Tsify;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::host::HostFailure;
use crate::host_link::PageLink;
use crate::page::{SideloadPage, Storage, settle, settle_value};
use crate::phone_check_failure::RESTART_INTO_FASTBOOT;
use crate::progress::Progress;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Tsify)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PhoneProblem {
    NoWebUsb,
    NotFound,
    Several,
    NotAccessible,
    NoInterface,
    InterfaceBusy,
}

/// The way of installing that speaks with the phone, which words each phone problem for the
/// person.
#[derive(Clone, Copy)]
pub(crate) enum InstallWay {
    Flash,
    Sideload,
}

impl PhoneProblem {
    pub(crate) fn cause(self, way: InstallWay) -> &'static str {
        match (self, way) {
            (Self::NoWebUsb, _) => "this browser does not let the page use USB",
            (Self::NotFound, _) => "the phone is not connected",
            (Self::Several, _) => "several connected devices look like the chosen phone",
            (Self::NotAccessible, _) => "the system does not let the browser open the phone",
            (Self::NoInterface, InstallWay::Flash) => {
                "the chosen device is not a phone in fastboot mode"
            }
            (Self::NoInterface, InstallWay::Sideload) => {
                "the chosen device is not reachable over adb"
            }
            (Self::InterfaceBusy, InstallWay::Flash) => {
                "another program uses the fastboot interface of the phone"
            }
            (Self::InterfaceBusy, InstallWay::Sideload) => {
                "another program holds the adb interface of the phone"
            }
        }
    }

    pub(crate) fn next_step(self, way: InstallWay) -> &'static str {
        match (self, way) {
            (Self::NoWebUsb, _) => "Open this page in a browser with WebUSB, such as Chromium.",
            (Self::NotFound | Self::Several, InstallWay::Flash) => {
                "Plug in only the phone and restart it into fastboot mode."
            }
            (Self::NotFound, InstallWay::Sideload) => {
                "Plug in the phone, restart it into the recovery, choose \"Apply update\", then \
                 connect the phone again."
            }
            (Self::Several, InstallWay::Sideload) => {
                "Plug in only the phone, restart it into the recovery, choose \"Apply update\", \
                 then connect the phone again."
            }
            (Self::NotAccessible, InstallWay::Flash) => {
                "Let the browser use the phone: on Linux, add a udev rule for it, on Windows, \
                 install the WinUSB driver for it."
            }
            (Self::NotAccessible, InstallWay::Sideload) => {
                "Add a udev rule on Linux or install the WinUSB driver on Windows so the browser \
                 can use the phone. Connect the phone again after you add the rule or the driver."
            }
            (Self::NoInterface, InstallWay::Flash) => RESTART_INTO_FASTBOOT,
            (Self::NoInterface, InstallWay::Sideload) => {
                "Restart the phone into the recovery and choose \"Apply update\" on it. Connect \
                 the phone on this page once it waits for the zip."
            }
            (Self::InterfaceBusy, InstallWay::Flash) => {
                "Close every other program and tab that uses the phone, such as fastboot or adb."
            }
            (Self::InterfaceBusy, InstallWay::Sideload) => {
                "Close every other program and tab that uses the phone, such as adb, then connect \
                 the phone again."
            }
        }
    }
}

#[derive(Deserialize, Tsify)]
#[serde(rename_all = "snake_case")]
enum PhoneOpening {
    Opened(
        #[serde(with = "serde_wasm_bindgen::preserve")]
        #[tsify(type = "PageLink")]
        JsValue,
    ),
    Unavailable(PhoneProblem),
}

#[wasm_bindgen(typescript_custom_section)]
const OPENING_KIND_DECLARATION: &str =
    r#"export type OpeningKind = KeyOfEachMember<PhoneOpening>;"#;

/// The end of the wait for the phone after its restart: the opening of the phone that came back,
/// or the report of the person that it did not come back.
#[derive(Deserialize, Tsify)]
#[serde(rename_all = "snake_case")]
enum PhoneReopening {
    CameBack(PhoneOpening),
    DidNotComeBack {},
}

#[wasm_bindgen(typescript_custom_section)]
const REOPENING_KIND_DECLARATION: &str =
    r#"export type ReopeningKind = KeyOfEachMember<PhoneReopening>;"#;

#[derive(Debug)]
pub(crate) enum OpenFailure {
    Unavailable(PhoneProblem),
    Page(HostFailure),
}

impl PhoneOpening {
    fn link(self) -> Result<PageLink, OpenFailure> {
        match self {
            Self::Opened(link) => PageLink::open(link).map_err(OpenFailure::Page),
            Self::Unavailable(problem) => Err(OpenFailure::Unavailable(problem)),
        }
    }
}

async fn link_of(called: Result<Promise, JsValue>) -> Result<PageLink, OpenFailure> {
    settle::<PhoneOpening>(called)
        .await
        .map_err(OpenFailure::Page)?
        .link()
}

/// The link to the phone that came back after its restart, or that it did not come back.
pub(crate) async fn returned_link_of(
    called: Result<Promise, JsValue>,
) -> Result<PhoneReturn<PageLink>, OpenFailure> {
    match settle(called).await.map_err(OpenFailure::Page)? {
        PhoneReopening::CameBack(opening) => opening.link().map(PhoneReturn::CameBack),
        PhoneReopening::DidNotComeBack {} => Ok(PhoneReturn::DidNotComeBack),
    }
}

/// Waits for the phone that the person chooses through `chosen`, reports that the run opens it,
/// and opens it with `open`.
pub(crate) async fn open_chosen_phone(
    storage: &Storage,
    chosen: Result<Promise, JsValue>,
    open: impl FnOnce(&JsValue) -> Result<Promise, JsValue>,
) -> Result<PageLink, OpenFailure> {
    let phone = settle_value(chosen).await.map_err(OpenFailure::Page)?;
    storage.report(&Progress::OpeningPhone);
    link_of(open(&phone)).await
}

/// Waits for the next phone that the person chooses and opens its adb interface.
pub(crate) async fn open_sideload_phone(
    page: &SideloadPage,
    storage: &Storage,
) -> Result<PageLink, OpenFailure> {
    open_chosen_phone(storage, page.chosen_phone(), |phone| page.open_phone(phone)).await
}
