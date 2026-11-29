// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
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
  type PhoneId,
  type UsbSystem,
} from "../device/usb.ts";
import { linkOf, openChosenPhone, openingOfReturned } from "../engine_doubles/contract_fixtures.ts";
import { ReaderRecordDouble } from "../engine_doubles/reader_record_double.ts";
import { servedStoredFiles } from "../engine_doubles/served_stored_files.ts";
import { OpeningKind, PhoneProblem, ReopeningKind } from "../wasm/contract_constants.ts";
import { WorkerMessageKind, type WorkerMessage } from "./messages.ts";
import { Waits } from "./waits.ts";
import { WorkerInstallPage } from "./worker_install_page.ts";

interface PageOnUsb {
  page: WorkerInstallPage;
  posted: WorkerMessage[];
  choosePhone: (phone: PhoneId) => void;
  reportPhoneNotBack: () => void;
  choiceSignals: AbortSignal[];
}

function pageOnUsb(usb: UsbSystem): PageOnUsb {
  const posted: WorkerMessage[] = [];
  const phonesChosen = new Waits<PhoneId>();
  phonesChosen.deliver(PHONE_ID);
  const choiceSignals: AbortSignal[] = [];
  const notBackReports = new Waits<void>();
  const page = new WorkerInstallPage({
    usbSystem: usb,
    phoneChosen: (choiceGivenUp) => {
      choiceSignals.push(choiceGivenUp);
      return phonesChosen.next(choiceGivenUp);
    },
    phoneNotBack: (waitGivenUp) => notBackReports.next(waitGivenUp),
    filesPicked: () => Promise.resolve([]),
    pauseBeforeRetry: () => undefined,
    post: (message) => posted.push(message),
    cpuPorts: [],
    readerRecord: new ReaderRecordDouble(),
    storedFiles: servedStoredFiles(),
  });
  return {
    page,
    posted,
    choosePhone: (phone) => phonesChosen.deliver(phone),
    reportPhoneNotBack: () => notBackReports.deliverToRunningWaits(),
    choiceSignals,
  };
}

test("opening a plugged phone opens a link to it", async () => {
  const phone = fastbootPhone();
  const { page } = pageOnUsb(new UsbSystemDouble([phone]));
  await linkOf(await openChosenPhone(page)).send(new Uint8Array([1]));
  assert.deepEqual(phone.sent.map(({ bytes }) => [...bytes]), [[1]]);
});

test("a phone that cannot be opened is unavailable with its problem", async () => {
  const { page } = pageOnUsb(new UsbSystemDouble([]));
  assert.deepEqual(await openChosenPhone(page), { [OpeningKind.Unavailable]: PhoneProblem.NotFound });
});

test("a failure other than an unavailable phone goes on to the engine", async () => {
  const phone = fastbootPhone();
  phone.refuse(DeviceStep.ClaimInterface, UsbErrorName.Network);
  phone.refuse(DeviceStep.Close, UsbErrorName.Network);
  const { page } = pageOnUsb(new UsbSystemDouble([phone]));
  await assert.rejects(openChosenPhone(page), PhoneNotReleased);
});

test("opening a phone again releases the phone opened before, then opens the phone chosen next", async () => {
  const phone = fastbootPhone();
  const other = fastbootPhone(OTHER_PHONE);
  const usb = new UsbSystemDouble([phone, other]);
  const { page, choosePhone } = pageOnUsb(usb);
  linkOf(await openChosenPhone(page));
  const opening = openChosenPhone(page);
  choosePhone(OTHER_PHONE_ID);
  await linkOf(await opening).send(new Uint8Array([4]));
  assert.equal(phone.opened, false);
  assert.deepEqual(other.sent.map(({ bytes }) => [...bytes]), [[4]]);
});

test("a phone cannot be reopened before it was opened", async () => {
  const { page } = pageOnUsb(new UsbSystemDouble([fastbootPhone()]));
  await assert.rejects(page.reopenPhone(), /reopened before it was opened/);
});

test("a phone that comes back by itself is opened again under one watch, and the wait for a phone choice ends", async () => {
  const phone = fastbootPhone();
  const usb = new UsbSystemDouble([phone]);
  const { page, choiceSignals } = pageOnUsb(usb);
  linkOf(await openChosenPhone(page));
  const watching = usb.listenerCount;
  const reopened = page.reopenPhone();
  await phone.closed();
  usb.unplug(phone);
  const returned = fastbootPhone();
  usb.plug(returned);
  await linkOf(openingOfReturned(await reopened)).send(new Uint8Array([2]));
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
  const { page, choosePhone } = pageOnUsb(usb);
  linkOf(await openChosenPhone(page));
  const reopened = page.reopenPhone();
  choosePhone(OTHER_PHONE_ID);
  await linkOf(openingOfReturned(await reopened)).send(new Uint8Array([3]));
  assert.deepEqual(other.sent.map(({ bytes }) => [...bytes]), [[3]]);
  assert.equal(phone.opened, false);
});

test("the same phone chosen again before it left waits for its return and opens the phone that came back", async () => {
  const phone = fastbootPhone();
  const usb = new UsbSystemDouble([phone]);
  const { page, choosePhone } = pageOnUsb(usb);
  linkOf(await openChosenPhone(page));
  const reopened = page.reopenPhone();
  await phone.closed();
  choosePhone(PHONE_ID);
  await waitForEventLoopTurn();
  assert.equal(phone.opened, false);
  usb.unplug(phone);
  const returned = fastbootPhone();
  usb.plug(returned);
  await linkOf(openingOfReturned(await reopened)).send(new Uint8Array([5]));
  assert.deepEqual(returned.sent.map(({ bytes }) => [...bytes]), [[5]]);
  assert.deepEqual(phone.sent, []);
});

test("the same phone chosen again after it left opens at once", async () => {
  const phone = fastbootPhone();
  const usb = new UsbSystemDouble([phone]);
  const { page, choosePhone } = pageOnUsb(usb);
  linkOf(await openChosenPhone(page));
  const reopened = page.reopenPhone();
  await phone.closed();
  usb.unplug(phone);
  choosePhone(PHONE_ID);
  assert.deepEqual(await reopened, { [ReopeningKind.CameBack]: { [OpeningKind.Unavailable]: PhoneProblem.NotFound } });
});

test("a report that the phone did not come back, sent while the link closes, ends the wait without opening a phone", async () => {
  const phone = fastbootPhone();
  const usb = new UsbSystemDouble([phone]);
  const { page, reportPhoneNotBack, choiceSignals } = pageOnUsb(usb);
  const unwatched = usb.listenerCount;
  linkOf(await openChosenPhone(page));
  const reopened = page.reopenPhone();
  reportPhoneNotBack();
  assert.deepEqual(await reopened, { [ReopeningKind.DidNotComeBack]: {} });
  await phone.closed();
  assert.equal(phone.opened, false);
  assert.equal(usb.listenerCount, unwatched);
  assert.deepEqual(
    choiceSignals.map(({ aborted }) => aborted),
    [false],
  );
});

test("a report that the phone did not come back, sent while the page waits for a phone choice, ends both waits", async () => {
  const phone = fastbootPhone();
  const usb = new UsbSystemDouble([phone]);
  const { page, reportPhoneNotBack, choiceSignals } = pageOnUsb(usb);
  const unwatched = usb.listenerCount;
  linkOf(await openChosenPhone(page));
  const reopened = page.reopenPhone();
  await phone.closed();
  await waitForEventLoopTurn();
  reportPhoneNotBack();
  assert.deepEqual(await reopened, { [ReopeningKind.DidNotComeBack]: {} });
  assert.equal(phone.opened, false);
  assert.equal(usb.listenerCount, unwatched);
  assert.deepEqual(
    choiceSignals.map(({ aborted }) => aborted),
    [false, true],
  );
});

test("a message of the phone goes to the page", () => {
  const { page, posted } = pageOnUsb(new UsbSystemDouble([]));
  page.showPhoneMessage("erasing userdata");
  assert.deepEqual(posted, [{ kind: WorkerMessageKind.PhoneMessage, text: "erasing userdata" }]);
});
