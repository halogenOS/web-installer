// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import type { InstallFailure } from "../wasm/contract.ts";
import { ZipHandoffKind, zipHandoffOf } from "./zip_handoff.ts";

const NO_WEB_USB: InstallFailure = { cause: "This browser does not support WebUSB.", nextStep: "Open the page in Chrome." };
const ZIP = new File(["zip"], "release.zip");

test("a browser with WebUSB sends the zip it holds over USB", () => {
  assert.deepEqual(zipHandoffOf({ storedZip: ZIP }, undefined), { kind: ZipHandoffKind.OverUsb, storedZip: ZIP });
});

test("a browser without WebUSB offers the zip it holds only as a file for adb sideload, never over USB", () => {
  assert.deepEqual(zipHandoffOf({ storedZip: ZIP }, NO_WEB_USB), { kind: ZipHandoffKind.SavedForAdb, storedZip: ZIP });
});

test("a zip the browser already downloaded goes to adb sideload, with or without WebUSB", () => {
  for (const usbProblem of [undefined, NO_WEB_USB]) {
    assert.deepEqual(zipHandoffOf({ storedZip: undefined }, usbProblem), { kind: ZipHandoffKind.DownloadedForAdb });
  }
});
