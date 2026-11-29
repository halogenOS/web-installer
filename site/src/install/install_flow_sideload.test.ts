// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { PHONE_ID, adbPhone } from "../browser_doubles/web_usb.ts";
import type { WorkerDouble } from "../browser_doubles/web_workers.ts";
import { ADB_INTERFACE } from "../device/usb.ts";
import { PageMessageKind, WorkerMessageKind } from "../engine/messages.ts";
import { storageRefused } from "../engine/install_failure.ts";
import { RELEASE } from "../engine_doubles/contract_fixtures.ts";
import { Stage } from "../wasm/contract_constants.ts";
import {
  askForThePhone,
  flowOnPage,
  NAMED_FAILURE,
  NAMED_REFUSAL,
  openThePhoneAsk,
  RUN_STOPPED_BY_NAMED_FAILURE,
  RUN_STOPPED_BY_REFUSED_STORAGE,
  takeThePhone,
  type FlowOnPage,
} from "./flow_on_page.ts";
import { Phase } from "./install_flow.ts";
import { InstallMethod, InstallStep } from "./install_steps.ts";

async function sideloadRun(context: TestContext): Promise<FlowOnPage & { engineWorker: WorkerDouble }> {
  const onPage = flowOnPage(context);
  onPage.usbSystem.choose = () => Promise.resolve(adbPhone());
  await onPage.flow.start();
  await onPage.flow.sideload();
  await onPage.workers.engine().firstPageMessage();
  openThePhoneAsk(onPage.workers.engine(), 0);
  return { ...onPage, engineWorker: onPage.workers.engine() };
}

test("a sideload requests persistent storage and runs the engine on the release before any phone is chosen", async (context) => {
  const { flow, files, engineWorker } = await sideloadRun(context);
  assert.equal(files.persistRequests, 1);
  assert.deepEqual([flow.phase.value, flow.method.value], [Phase.Running, InstallMethod.Sideload]);
  assert.ok(engineWorker.pageMessages[0]?.kind === PageMessageKind.Sideload);
  assert.equal(engineWorker.pageMessages[0].releaseTag, RELEASE.tag);
});

test("connecting the phone of a sideload offers adb devices once the risk is accepted, and the phone goes to the run, which shows it connecting from the click", async (context) => {
  const { flow, usbSystem, engineWorker } = await sideloadRun(context);
  askForThePhone(engineWorker);
  await flow.connect();
  assert.equal(engineWorker.pageMessages.length, 1);
  flow.riskAccepted.value = true;
  await flow.connect();
  assert.deepEqual(usbSystem.requestedFilters, [[ADB_INTERFACE.filter]]);
  assert.deepEqual(engineWorker.pageMessages.slice(1), [{ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 }]);
  assert.deepEqual(flow.connectScreen.value, { method: InstallMethod.Sideload, connecting: true, refusal: undefined });
  takeThePhone(engineWorker, 0);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.OpeningPhone } });
  assert.deepEqual(flow.connectScreen.value, { method: InstallMethod.Sideload, connecting: true, refusal: undefined });
});

test("a phone that the sideload refuses lets the person connect a phone again, and sending the zip clears the refusal", async (context) => {
  const { flow, engineWorker } = await sideloadRun(context);
  askForThePhone(engineWorker);
  flow.riskAccepted.value = true;
  await flow.connect();
  takeThePhone(engineWorker, 0);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.OpeningPhone } });
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.PhoneRefused, failure: NAMED_REFUSAL, phoneMayShowInstallResult: false } });
  assert.equal(flow.step.value, InstallStep.Phone);
  assert.deepEqual(flow.connectScreen.value, {
    method: InstallMethod.Sideload,
    connecting: false,
    refusal: { failure: NAMED_FAILURE, phoneMayShowInstallResult: false },
  });
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.SendingPackage, done: 1, total: 4 } });
  assert.deepEqual([flow.step.value, flow.connectFailure.value], [InstallStep.Write, undefined]);
});

test("a connection that ended after the whole zip went out shows that the phone may show the result until the next choice or send", async (context) => {
  const { flow, engineWorker } = await sideloadRun(context);
  const endedAfterZipSent = { stage: Stage.PhoneRefused, failure: NAMED_REFUSAL, phoneMayShowInstallResult: true } as const;
  askForThePhone(engineWorker);
  flow.riskAccepted.value = true;
  await flow.connect();
  takeThePhone(engineWorker, 0);
  openThePhoneAsk(engineWorker, 1);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: endedAfterZipSent });
  assert.equal(flow.connectScreen.value?.refusal?.phoneMayShowInstallResult, true);
  askForThePhone(engineWorker);
  await flow.connect();
  assert.equal(flow.connectScreen.value?.refusal, undefined);
  takeThePhone(engineWorker, 1);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: endedAfterZipSent });
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.SendingPackage, done: 1, total: 4 } });
  assert.equal(flow.connectScreen.value?.refusal, undefined);
});

test("a sideload whose zip the recovery took ends as handed over on the done step", async (context) => {
  const { flow, engineWorker, page } = await sideloadRun(context);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.SideloadEnded, filesKept: undefined } });
  assert.deepEqual([flow.phase.value, flow.step.value], [Phase.HandedOver, InstallStep.Done]);
  assert.equal(engineWorker.stopped, true);
  assert.equal(page.asksBeforeLeaving(), false);
});

test("a sideload that ended with stored files it could not delete keeps that failure for the done step", async (context) => {
  const { flow, engineWorker } = await sideloadRun(context);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.SideloadEnded, filesKept: NAMED_FAILURE } });
  assert.deepEqual([flow.phase.value, flow.reports.filesKept], [Phase.HandedOver, NAMED_FAILURE]);
});

test("starting again after a stopped sideload runs it again", async (context) => {
  const { flow, engineWorker, workers } = await sideloadRun(context);
  engineWorker.sendToPage(RUN_STOPPED_BY_NAMED_FAILURE);
  flow.startAgain();
  await workers.engines()[1]?.firstPageMessage();
  assert.deepEqual([flow.phase.value, flow.method.value], [Phase.Running, InstallMethod.Sideload]);
});

test("a sideload whose engine worker meets the refused storage stops with the refused storage, and the engine worker gets its stop", async (context) => {
  const { flow, engineWorker } = await sideloadRun(context);
  engineWorker.sendToPage(RUN_STOPPED_BY_REFUSED_STORAGE);
  assert.deepEqual([flow.phase.value, flow.failure.value, engineWorker.stopped], [Phase.Stopped, storageRefused(), true]);
});

test("cancelling a sideload ends it and goes back to the releases", async (context) => {
  const { flow, engineWorker } = await sideloadRun(context);
  flow.cancel();
  assert.equal(engineWorker.stopped, true);
  assert.equal(flow.phase.value, Phase.Choosing);
});
