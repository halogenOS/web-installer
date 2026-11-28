// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DeviceStep,
  OTHER_PHONE,
  OTHER_PHONE_ID,
  PHONE_ID,
  UsbSystemDouble,
  fastbootPhone,
} from "../browser_doubles/web_usb.ts";
import {
  PhoneNotReleased,
  UsbErrorName,
  browserUsb,
  type PhoneId,
  type UsbSystem,
} from "../device/usb.ts";
import { linkOf } from "../engine_doubles/contract_fixtures.ts";
import { servedStoredFiles } from "../engine_doubles/served_stored_files.ts";
import { OpeningKind, PhoneProblem } from "../wasm/contract_constants.ts";
import { WorkerMessageKind, type WorkerMessage } from "./messages.ts";
import { Waits } from "./waits.ts";
import { WorkerInstallPage } from "./worker_install_page.ts";

interface PageOnUsb {
  page: WorkerInstallPage;
  posted: WorkerMessage[];
  choosePhone: (phone: PhoneId) => void;
  choiceSignals: AbortSignal[];
}

function pageOnUsb(findUsb: () => UsbSystem): PageOnUsb {
  const posted: WorkerMessage[] = [];
  const phonesChosen = new Waits<PhoneId>();
  phonesChosen.deliver(PHONE_ID);
  const choiceSignals: AbortSignal[] = [];
  const page = new WorkerInstallPage({
    findUsb,
    phoneChosen: (choiceGivenUp) => {
      choiceSignals.push(choiceGivenUp);
      return phonesChosen.next(choiceGivenUp);
    },
    filesPicked: () => Promise.resolve([]),
    pauseBeforeRetry: () => undefined,
    post: (message) => posted.push(message),
    cpuPorts: [],
    storedFiles: servedStoredFiles(),
  });
  return { page, posted, choosePhone: (phone) => phonesChosen.deliver(phone), choiceSignals };
}

test("opening a plugged phone opens a link to it", async () => {
  const phone = fastbootPhone();
  const { page } = pageOnUsb(() => new UsbSystemDouble([phone]));
  await linkOf(await page.openPhone()).send(new Uint8Array([1]));
  assert.deepEqual(phone.sent.map(({ bytes }) => [...bytes]), [[1]]);
});

test("a phone that cannot be opened is unavailable with its problem", async () => {
  const { page: missing } = pageOnUsb(() => new UsbSystemDouble([]));
  const { page: withoutUsb } = pageOnUsb(() => browserUsb({ navigator: {} }));
  assert.deepEqual(await missing.openPhone(), { [OpeningKind.Unavailable]: PhoneProblem.NotFound });
  assert.deepEqual(await withoutUsb.openPhone(), { [OpeningKind.Unavailable]: PhoneProblem.NoWebUsb });
});

test("a failure other than an unavailable phone goes on to the engine", async () => {
  const phone = fastbootPhone();
  phone.refuse(DeviceStep.ClaimInterface, UsbErrorName.Network);
  phone.refuse(DeviceStep.Close, UsbErrorName.Network);
  const { page } = pageOnUsb(() => new UsbSystemDouble([phone]));
  await assert.rejects(page.openPhone(), PhoneNotReleased);
});

test("opening a phone again releases the phone opened before, then opens the phone chosen next", async () => {
  const phone = fastbootPhone();
  const other = fastbootPhone(OTHER_PHONE);
  const usb = new UsbSystemDouble([phone, other]);
  const { page, choosePhone } = pageOnUsb(() => usb);
  linkOf(await page.openPhone());
  const opening = page.openPhone();
  choosePhone(OTHER_PHONE_ID);
  await linkOf(await opening).send(new Uint8Array([4]));
  assert.equal(phone.opened, false);
  assert.deepEqual(other.sent.map(({ bytes }) => [...bytes]), [[4]]);
});

test("a phone cannot be reopened before it was opened", async () => {
  const { page } = pageOnUsb(() => new UsbSystemDouble([fastbootPhone()]));
  await assert.rejects(page.reopenPhone(), /reopened before it was opened/);
});

test("a phone that comes back by itself is opened again under one watch, and the wait for a phone choice ends", async () => {
  const phone = fastbootPhone();
  const usb = new UsbSystemDouble([phone]);
  const { page, choiceSignals } = pageOnUsb(() => usb);
  linkOf(await page.openPhone());
  const watching = usb.listenerCount;
  const reopened = page.reopenPhone();
  await phone.closed();
  usb.unplug(phone);
  const returned = fastbootPhone();
  usb.plug(returned);
  await linkOf(await reopened).send(new Uint8Array([2]));
  assert.deepEqual(returned.sent.map(({ bytes }) => [...bytes]), [[2]]);
  assert.equal(usb.listenerCount, watching);
  assert.deepEqual(
    choiceSignals.map(({ aborted }) => aborted),
    [false, true],
  );
});

test("a phone chosen again while the page waits is the phone that opens", async () => {
  const phone = fastbootPhone();
  const other = fastbootPhone(OTHER_PHONE);
  const usb = new UsbSystemDouble([phone, other]);
  const { page, choosePhone } = pageOnUsb(() => usb);
  linkOf(await page.openPhone());
  const reopened = page.reopenPhone();
  choosePhone(OTHER_PHONE_ID);
  await linkOf(await reopened).send(new Uint8Array([3]));
  assert.deepEqual(other.sent.map(({ bytes }) => [...bytes]), [[3]]);
  assert.equal(phone.opened, false);
});

test("a message of the phone goes to the page", () => {
  const { page, posted } = pageOnUsb(() => new UsbSystemDouble([]));
  page.showPhoneMessage("erasing userdata");
  assert.deepEqual(posted, [{ kind: WorkerMessageKind.PhoneMessage, text: "erasing userdata" }]);
});
