// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { OTHER_PHONE, OTHER_PHONE_ID, PHONE_ID, UsbSystemDouble, adbPhone, fastbootPhone } from "../browser_doubles/web_usb.ts";
import type { PhoneId } from "../device/usb.ts";
import { linkOf, openChosenPhone } from "../engine_doubles/contract_fixtures.ts";
import { ReaderRecordDouble } from "../engine_doubles/reader_record_double.ts";
import { servedStoredFiles } from "../engine_doubles/served_stored_files.ts";
import { OpeningKind, PhoneProblem } from "../wasm/contract_constants.ts";
import { WorkerSideloadPage } from "./worker_sideload_page.ts";

function pageWithChoices(usb: UsbSystemDouble, choices: PhoneId[]): WorkerSideloadPage {
  return new WorkerSideloadPage({
    usbSystem: usb,
    phoneChosen: () => {
      const phone = choices.shift();
      return phone === undefined ? Promise.reject(new Error("The test chose no further phone.")) : Promise.resolve(phone);
    },
    filesPicked: () => Promise.resolve([]),
    pauseBeforeRetry: () => undefined,
    post: () => undefined,
    cpuPorts: [],
    readerRecord: new ReaderRecordDouble(),
    storedFiles: servedStoredFiles(),
  });
}

test("each opening opens the adb interface of the next chosen phone and closes the phone opened before", async () => {
  const phone = adbPhone();
  const other = adbPhone(OTHER_PHONE);
  const page = pageWithChoices(new UsbSystemDouble([phone, other]), [PHONE_ID, OTHER_PHONE_ID]);
  linkOf(await openChosenPhone(page));
  await linkOf(await openChosenPhone(page)).send(new Uint8Array([1]));
  assert.equal(phone.opened, false);
  assert.deepEqual(other.sent.map(({ bytes }) => [...bytes]), [[1]]);
});

test("a chosen device without an adb interface is unavailable for the sideload", async () => {
  const page = pageWithChoices(new UsbSystemDouble([fastbootPhone()]), [PHONE_ID]);
  assert.deepEqual(await openChosenPhone(page), { [OpeningKind.Unavailable]: PhoneProblem.NoInterface });
});

test("the next opening and the closing release a link whose device was closed or left, and the run goes on", async () => {
  const phone = adbPhone();
  const other = adbPhone(OTHER_PHONE);
  const usb = new UsbSystemDouble([phone, other]);
  const page = pageWithChoices(usb, [PHONE_ID, OTHER_PHONE_ID]);
  linkOf(await openChosenPhone(page));
  await phone.close();
  linkOf(await openChosenPhone(page));
  usb.unplug(other);
  await assert.doesNotReject(page.closePhone());
});

test("closing without an open link releases nothing", async () => {
  await assert.doesNotReject(pageWithChoices(new UsbSystemDouble([]), []).closePhone());
});
