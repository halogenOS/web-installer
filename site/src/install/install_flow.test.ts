// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { isDeepStrictEqual } from "node:util";
import { watch, type Ref } from "vue";
import { whileSiteDataBlocked } from "../browser_doubles/blocked_site_data.ts";
import { failWhenIdle, waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { provideGlobal } from "../browser_doubles/globals.ts";
import { writeStoredFile } from "../browser_doubles/origin_private_files.ts";
import { SaveFilePickerError } from "../browser_doubles/save_file_picker.ts";
import {
  OTHER_PHONE,
  OTHER_PHONE_ID,
  PHONE_ID,
  adbPhone,
  fastbootPhone,
  type UsbDeviceDouble,
} from "../browser_doubles/web_usb.ts";
import type { WorkerDouble } from "../browser_doubles/web_workers.ts";
import { UsbErrorName } from "../device/usb.ts";
import { sharedMemoryUnavailable, storageRefused } from "../engine/install_failure.ts";
import { PageMessageKind, WorkerMessageKind, type WorkerMessage } from "../engine/messages.ts";
import { ListingEnd } from "../engine/page_engine.ts";
import { RELEASE } from "../engine_doubles/contract_fixtures.ts";
import { createPackageFile } from "../store/install_store.ts";
import { holdStoredFileHandles } from "../store/stored_file_locks.ts";
import { FileChoice } from "../store/package_file.ts";
import {
  AskedFiles,
  AwaitedFileStateKind,
  BuildStepKind,
  CheckVerdict,
  PhoneCheckKind,
  PhoneMode,
  PhoneProblem,
  PickStateKind,
  RefusalNextStepKind,
  Stage,
  UserspaceReadingKind,
} from "../wasm/contract_constants.ts";
import type {
  AskedGroupReport,
  AwaitedFileState,
  InstallFailure,
  InstallPlan,
  ListedRelease,
  Progress,
} from "../wasm/contract.ts";
import { InstallMethod, InstallStep, METHODS } from "./install_steps.ts";
import {
  askForThePhone,
  endStoppedEngines,
  flowOnPage,
  giveUpThePhoneAsk,
  listed,
  NAMED_FAILURE,
  NAMED_REFUSAL,
  openThePhoneAsk,
  phoneProblemFailure,
  RUN_STOPPED_BY_NAMED_FAILURE,
  RUN_STOPPED_BY_REFUSED_STORAGE,
  rolesOfWorkersNotEnded,
  SAVE_DIALOG_FAILURE,
  takeThePhone,
  type FlowOnPage,
  type InstallFlow,
} from "./flow_on_page.ts";
import { Phase } from "./install_flow.ts";
import { KeptDownloadsStateKind, type KeptDownloadsState } from "./kept_downloads_state.ts";
import { NO_IMAGE_REPORTS } from "./run_reports.ts";

const OTHER_RELEASE: ListedRelease = { ...RELEASE, tag: "xos-17.0-20261119-pong", device: "pong" };
const UNLISTED_TAG = "xos-16.2-20260101";

function blockedUsb(): Promise<never> {
  return Promise.reject(new DOMException("USB is blocked by the permissions policy.", UsbErrorName.Security));
}

// A failure that the flow names comes with the thrown text in its cause. The rest of the failure is text for people,
// so the test does not compare it.
function assertStoppedBy(failure: InstallFailure | undefined, thrown: string): void {
  assert.ok(failure !== undefined);
  assert.ok(failure.cause.includes(thrown), failure.cause);
}

async function flashRun(context: TestContext): Promise<FlowOnPage & { engineWorker: WorkerDouble }> {
  const onPage = flowOnPage(context);
  onPage.usbSystem.choose = () => Promise.resolve(fastbootPhone());
  await onPage.flow.start();
  await onPage.flow.flash();
  await onPage.workers.engine().firstPageMessage();
  openThePhoneAsk(onPage.workers.engine(), 0);
  return { ...onPage, engineWorker: onPage.workers.engine() };
}

function reached<T>(source: Ref<T>, matches: (value: T) => boolean): Promise<void> {
  if (matches(source.value)) return Promise.resolve();
  return failWhenIdle(
    new Promise((resolve) => {
      const stop = watch(
        source,
        (now) => {
          if (!matches(now)) return;
          stop();
          resolve();
        },
        { flush: "sync" },
      );
    }),
  );
}

function packageSaved(storedZip: File | undefined): WorkerMessage {
  return { kind: WorkerMessageKind.PackageSaved, progress: { stage: Stage.PackageSaved, filesKept: undefined }, storedZip };
}

function reachedPhase(flow: InstallFlow, phase: Phase): Promise<void> {
  return reached(flow.phase, (now) => now === phase);
}

function keptDownloadsShown(flow: InstallFlow, expected: KeptDownloadsState): Promise<void> {
  return reached(flow.keptDownloads, (now) => isDeepStrictEqual(now, expected));
}

test("starting lists the releases for the release linked in the address and chooses the only one listed", async (context) => {
  const { flow, engine, page } = flowOnPage(context);
  page.location.search = `?release=${RELEASE.tag}`;
  await flow.start();
  assert.deepEqual(engine.linkedTags, [RELEASE.tag]);
  assert.deepEqual(flow.listing.value, listed(RELEASE));
  assert.equal(flow.chosen.value, RELEASE);
  assert.equal(flow.usbProblem.value, undefined);
});

test("nothing is chosen from several listed releases", async (context) => {
  const { flow, engine } = flowOnPage(context);
  engine.answerListing = () => Promise.resolve(listed(RELEASE, OTHER_RELEASE));
  await flow.start();
  assert.equal(flow.chosen.value, undefined);
});

test("nothing is chosen beside a linked release that is not listed", async (context) => {
  const { flow, engine, page } = flowOnPage(context);
  page.location.search = `?release=${UNLISTED_TAG}`;
  engine.answerListing = () => Promise.resolve({ kind: ListingEnd.Listed, releases: [RELEASE], unlistedTag: UNLISTED_TAG });
  await flow.start();
  assert.deepEqual(engine.linkedTags, [UNLISTED_TAG]);
  assert.equal(flow.chosen.value, undefined);
});

test("an empty `?release=` links nothing", async (context) => {
  const { flow, engine, page } = flowOnPage(context);
  page.location.search = "?release=";
  await flow.start();
  assert.deepEqual(engine.linkedTags, [undefined]);
});

test("a listing that fails in the page ends as failed with a stopped page", async (context) => {
  const { flow, engine } = flowOnPage(context);
  const thrown = new TypeError("The engine cannot read the site.");
  engine.answerListing = () => Promise.reject(thrown);
  await flow.start();
  assert.ok(flow.listing.value?.kind === ListingEnd.Failed);
  assertStoppedBy(flow.listing.value.failure, thrown.message);
  assert.equal(flow.chosen.value, undefined);
});

test("a listing that ends as failed shows no USB problem, also in a browser without WebUSB", async (context) => {
  const { flow, engine } = flowOnPage(context, {});
  engine.answerListing = () => Promise.resolve({ kind: ListingEnd.Failed, failure: NAMED_FAILURE });
  await flow.start();
  assert.deepEqual(flow.listing.value, { kind: ListingEnd.Failed, failure: NAMED_FAILURE });
  assert.equal(flow.usbProblem.value, undefined);
});

test("each retry of the listing shows while the releases load", async (context) => {
  const { flow, engine } = flowOnPage(context);
  const shown: (number | undefined)[] = [];
  engine.answerListing = (reportRetry) => {
    reportRetry(1);
    shown.push(flow.listingRetries.value);
    return Promise.resolve(listed(RELEASE));
  };
  await flow.start();
  assert.deepEqual(shown, [1]);
});

test("a browser without WebUSB shows the problem that the engine returns for it once the releases are listed", async (context) => {
  const { flow } = flowOnPage(context, {});
  await flow.start();
  assert.deepEqual(flow.usbProblem.value, phoneProblemFailure(PhoneProblem.NoWebUsb));
});

test("the step follows the phase, and the stage of the run while the run goes on or after it stopped", async (context) => {
  const { flow, usbSystem, workers } = flowOnPage(context);
  usbSystem.choose = () => Promise.resolve(fastbootPhone());
  await flow.start();
  const steps = [flow.step.value];
  await flow.flash();
  steps.push(flow.step.value);
  askForThePhone(workers.engine());
  steps.push(flow.step.value);
  flow.riskAccepted.value = true;
  await flow.connect();
  steps.push(flow.step.value);
  workers.engine().sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.Sending, done: 1, total: 2 } });
  steps.push(flow.step.value);
  workers.engine().sendToPage(RUN_STOPPED_BY_NAMED_FAILURE);
  steps.push(flow.step.value);
  assert.deepEqual(steps, [
    InstallStep.Release,
    InstallStep.Build,
    InstallStep.Phone,
    InstallStep.Phone,
    InstallStep.Write,
    InstallStep.Write,
  ]);
});

test("saving the zip requests persistent storage and runs the release into the chosen file, and the page shows a leave prompt until the run ends", async (context) => {
  const { flow, page, workers, files } = flowOnPage(context);
  const chosen = await files.root.getFileHandle("chosen.zip", { create: true });
  const requestsBeforeDialog: number[] = [];
  page.showSaveFilePicker = () => {
    requestsBeforeDialog.push(files.persistRequests);
    return Promise.resolve(chosen);
  };
  await flow.start();
  assert.equal(page.asksBeforeLeaving(), false);
  await flow.saveZip();
  assert.deepEqual(requestsBeforeDialog, [1]);
  assert.equal(files.persistRequests, 1);
  assert.equal(flow.phase.value, Phase.Running);
  assert.equal(flow.method.value, InstallMethod.Zip);
  const start = await workers.engine().firstPageMessage();
  assert.ok(start.kind === PageMessageKind.SavePackage);
  assert.deepEqual(start.target, { kind: FileChoice.Chosen, file: chosen });
  assert.equal(start.releaseTag, RELEASE.tag);
  assert.equal(page.asksBeforeLeaving(), true);
});

test("a zip run stays on its one step after the release, from the save dialog to the saved zip, and its rail lists only those two", async (context) => {
  const { flow, page, workers, files } = flowOnPage(context);
  const chosen = await files.root.getFileHandle("chosen.zip", { create: true });
  page.showSaveFilePicker = () => Promise.resolve(chosen);
  await flow.start();
  const steps = [flow.step.value];
  await flow.saveZip();
  const reports: Progress[] = [
    { stage: Stage.ReadingRelease },
    { stage: Stage.ChoosingFiles, groups: [{ asked: AskedFiles.StockFirmware, files: [] }], picks: [] },
    { stage: Stage.Building, partition: "vendor", done: 1, total: 2 },
    { stage: Stage.Waiting, step: { kind: BuildStepKind.Zip }, awaited: { kind: BuildStepKind.Image, partition: "vendor" } },
    { stage: Stage.WritingPackage, done: 1, total: 2 },
  ];
  for (const progress of reports) {
    workers.engine().sendToPage({ kind: WorkerMessageKind.Progress, progress });
    steps.push(flow.step.value);
  }
  workers.engine().sendToPage(packageSaved(undefined));
  await reachedPhase(flow, Phase.Saved);
  steps.push(flow.step.value);
  assert.deepEqual(steps, [InstallStep.Release, ...reports.map(() => InstallStep.Save), InstallStep.Save]);
  assert.deepEqual(flow.run.value.steps, [InstallStep.Release, InstallStep.Save]);
});

test("saving the zip without a chosen release requests no persistent storage and starts nothing", async (context) => {
  const { flow, engine, workers, files } = flowOnPage(context);
  engine.answerListing = () => Promise.resolve(listed(RELEASE, OTHER_RELEASE));
  await flow.start();
  await flow.saveZip();
  assert.equal(files.persistRequests, 0);
  assert.equal(flow.phase.value, Phase.Choosing);
  assert.deepEqual(workers.engines(), []);
});

test("a zip saved into a file chosen in the save dialog ends the run without a stored zip to hand over", async (context) => {
  const { flow, page, workers, files } = flowOnPage(context);
  const chosen = await files.root.getFileHandle("chosen.zip", { create: true });
  page.showSaveFilePicker = () => Promise.resolve(chosen);
  await flow.start();
  await keptDownloadsShown(flow, { kind: KeptDownloadsStateKind.Kept, size: 0 });
  await flow.saveZip();
  workers.engine().sendToPage(packageSaved(undefined));
  await reachedPhase(flow, Phase.Saved);
  assert.equal(flow.savedZip.value?.storedZip, undefined);
  const ofEndedSession = [...workers.all];
  await endStoppedEngines(workers);
  assert.deepEqual(rolesOfWorkersNotEnded(ofEndedSession), []);
});

test("a closed save dialog starts nothing, and a failed one shows the failure the engine returns", async (context) => {
  const { flow, page, workers } = flowOnPage(context);
  await flow.start();
  page.showSaveFilePicker = () => Promise.reject(new DOMException("The user aborted a request.", SaveFilePickerError.Abort));
  await flow.saveZip();
  assert.equal(flow.zipProblem.value, undefined);
  page.showSaveFilePicker = () => Promise.reject(new DOMException("The file cannot be chosen.", SaveFilePickerError.Security));
  await flow.saveZip();
  assert.deepEqual(flow.zipProblem.value, SAVE_DIALOG_FAILURE);
  assert.equal(flow.phase.value, Phase.Choosing);
  assert.deepEqual(workers.engines(), []);
});

test("a zip kept in page storage is handed over together with the message that the run saved it, and the run ends", async (context) => {
  const { flow, page, workers } = flowOnPage(context);
  await flow.start();
  await flow.saveZip();
  const start = await workers.engine().firstPageMessage();
  assert.deepEqual(start.kind === PageMessageKind.SavePackage && start.target, {
    kind: FileChoice.Stored,
    name: `${RELEASE.build}.zip`,
  });
  const storedZip = new File([new Uint8Array([1])], `${RELEASE.build}.zip`);
  workers.engine().sendToPage(packageSaved(storedZip));
  assert.equal(flow.phase.value, Phase.Saved);
  assert.equal(flow.savedZip.value?.storedZip, storedZip);
  const ofEndedSession = [...workers.all];
  await endStoppedEngines(workers);
  assert.deepEqual(rolesOfWorkersNotEnded(ofEndedSession), []);
  assert.equal(page.asksBeforeLeaving(), false);
});

const SAVED_PLAN: InstallPlan = {
  device: RELEASE.device,
  build: RELEASE.build,
  shipped: ["boot"],
  built: ["vendor"],
  withStockFiles: [],
  sources: [],
  stockFiles: [],
  install: [],
  erasesOnWipe: false,
};

async function zipReady(context: TestContext): Promise<FlowOnPage & { storedZip: File }> {
  const onPage = flowOnPage(context);
  onPage.usbSystem.choose = () => Promise.resolve(adbPhone());
  await onPage.flow.start();
  await onPage.flow.saveZip();
  const saving = onPage.workers.engine();
  saving.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.ReleaseRead, ...SAVED_PLAN } });
  const storedZip = new File([new Uint8Array([1])], `${RELEASE.build}.zip`);
  saving.sendToPage(packageSaved(storedZip));
  await reachedPhase(onPage.flow, Phase.Saved);
  return { ...onPage, storedZip };
}

test("sideloading the ready zip sends that zip to the phone without building it again, once the session that saved it has let go of the stored files", async (context) => {
  const { flow, workers, storedZip, page } = await zipReady(context);
  const ofSavingSession = [...workers.all];
  // Stands in for the worker of the saving session that still holds the stored files.
  const releaseStoredFiles = await holdStoredFileHandles();
  await flow.sideloadSavedZip();
  assert.deepEqual([flow.phase.value, flow.method.value, flow.step.value], [Phase.Running, InstallMethod.Sideload, InstallStep.Phone]);
  assert.deepEqual(flow.reports.plan, SAVED_PLAN);
  assert.equal(page.asksBeforeLeaving(), true);
  const [, sending] = workers.engines();
  assert.ok(sending !== undefined);
  await waitForEventLoopTurn();
  assert.deepEqual(sending.pageMessages, []);
  releaseStoredFiles();
  await endStoppedEngines(workers);
  assert.deepEqual(rolesOfWorkersNotEnded(ofSavingSession), []);
  const start = await sending.firstPageMessage();
  assert.deepEqual([start.kind, start.kind === PageMessageKind.SideloadSavedPackage && start.zip], [
    PageMessageKind.SideloadSavedPackage,
    storedZip,
  ]);
});

test("the phone of a sideload of the ready zip goes to the run, and the run ends as handed over with no worker left", async (context) => {
  const { flow, workers } = await zipReady(context);
  await flow.sideloadSavedZip();
  await endStoppedEngines(workers);
  const [, sending] = workers.engines();
  assert.ok(sending !== undefined);
  await sending.firstPageMessage();
  askForThePhone(sending);
  openThePhoneAsk(sending, 0);
  flow.riskAccepted.value = true;
  await flow.connect();
  assert.deepEqual(sending.pageMessages.slice(1), [{ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 }]);
  takeThePhone(sending, 0);
  sending.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.SendingPackage, done: 1, total: 2 } });
  assert.equal(flow.step.value, InstallStep.Write);
  sending.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.SideloadEnded, filesKept: undefined } });
  assert.deepEqual([flow.phase.value, flow.step.value, flow.reports.plan?.build], [Phase.HandedOver, InstallStep.Done, RELEASE.build]);
  await endStoppedEngines(workers);
  assert.deepEqual(rolesOfWorkersNotEnded(workers.all), []);
});

test("sideloading the ready zip twice at once starts one run", async (context) => {
  const { flow, workers } = await zipReady(context);
  await Promise.all([flow.sideloadSavedZip(), flow.sideloadSavedZip()]);
  assert.equal(workers.engines().length, 2);
});

test("a zip saved into a file chosen in the save dialog has no ready zip to sideload, and asking for it starts nothing", async (context) => {
  const { flow, page, workers, files } = flowOnPage(context);
  page.showSaveFilePicker = () => files.root.getFileHandle("chosen.zip", { create: true });
  await flow.start();
  await flow.saveZip();
  workers.engine().sendToPage(packageSaved(undefined));
  await reachedPhase(flow, Phase.Saved);
  await flow.sideloadSavedZip();
  assert.equal(flow.phase.value, Phase.Saved);
  assert.equal(workers.engines().length, 1);
});

test("starting again after a stopped sideload of the ready zip runs the sideload of the release", async (context) => {
  const { flow, workers } = await zipReady(context);
  await flow.sideloadSavedZip();
  await endStoppedEngines(workers);
  workers.engines()[1]?.sendToPage(RUN_STOPPED_BY_NAMED_FAILURE);
  assert.equal(flow.phase.value, Phase.Stopped);
  flow.startAgain();
  await reachedPhase(flow, Phase.Running);
  await endStoppedEngines(workers);
  const again = await workers.engines()[2]?.firstPageMessage();
  assert.deepEqual([again?.kind, again?.kind === PageMessageKind.Sideload && again.releaseTag], [
    PageMessageKind.Sideload,
    RELEASE.tag,
  ]);
});

test("on a page without shared memory, saving the zip stops at once with the failure that says so, and starts no worker", async (context) => {
  const { flow, workers } = flowOnPage(context);
  provideGlobal(context, globalThis, "crossOriginIsolated", false);
  await flow.start();
  await flow.saveZip();
  assert.equal(flow.phase.value, Phase.Stopped);
  assert.deepEqual(flow.failure.value, sharedMemoryUnavailable());
  assert.deepEqual(workers.engines(), []);
});

test("in a browser that blocks the data of the site, saving the zip stops with the refused storage, and the engine worker gets only the stop", async (context) => {
  const { flow, workers, files } = flowOnPage(context);
  await whileSiteDataBlocked(context, files, async () => {
    await flow.start();
    await flow.saveZip();
    await reachedPhase(flow, Phase.Stopped);
    assert.deepEqual([flow.failure.value, workers.engine().pageMessages], [storageRefused(), [{ kind: PageMessageKind.Stop }]]);
  });
});

test("a crash of a processor worker stops the zip as a stopped page with the crash message", async (context) => {
  const { flow, workers } = flowOnPage(context);
  await flow.start();
  await flow.saveZip();
  const [cpu] = workers.cpu();
  assert.ok(cpu !== undefined);
  cpu.fail("The processor worker ran out of memory.");
  assert.equal(flow.phase.value, Phase.Stopped);
  assertStoppedBy(flow.failure.value, "The processor worker ran out of memory.");
});

test("flashing over USB requests persistent storage and runs the install of the release before any phone is chosen, and offers no phone choice before the run tells which phone ask is open", async (context) => {
  const { flow, usbSystem, workers, files } = flowOnPage(context);
  await flow.start();
  await flow.flash();
  flow.riskAccepted.value = true;
  await flow.connect();
  assert.equal(files.persistRequests, 1);
  assert.equal(flow.phase.value, Phase.Running);
  assert.equal(flow.method.value, InstallMethod.Flash);
  assert.equal(flow.step.value, InstallStep.Build);
  const start = await workers.engine().firstPageMessage();
  assert.ok(start.kind === PageMessageKind.Install);
  assert.equal(start.releaseTag, RELEASE.tag);
  assert.equal("phone" in start, false);
  assert.equal(usbSystem.requestedFilters.length, 0);
});

test("connecting needs the accepted risk, then sends the phone chosen in the browser to the running install, which shows it connecting from the click until it opens the phone", async (context) => {
  const { flow, usbSystem, engineWorker } = await flashRun(context);
  askForThePhone(engineWorker);
  await flow.connect();
  assert.equal(usbSystem.requestedFilters.length, 0);
  flow.riskAccepted.value = true;
  await flow.connect();
  assert.deepEqual(engineWorker.pageMessages.slice(1), [{ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 }]);
  assert.equal(flow.connectScreen.value?.connecting, true);
  takeThePhone(engineWorker, 0);
  assert.equal(flow.connectScreen.value?.connecting, true);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.OpeningPhone } });
  assert.equal(flow.step.value, InstallStep.Phone);
  assert.equal(flow.connectScreen.value?.connecting, true);
});

test("a second click on Connect before the run takes the chosen phone sends no second phone", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  askForThePhone(engineWorker);
  flow.riskAccepted.value = true;
  await Promise.all([flow.connect(), flow.connect()]);
  askForThePhone(engineWorker);
  await flow.connect();
  assert.deepEqual(engineWorker.pageMessages.slice(1), [{ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 }]);
  takeThePhone(engineWorker, 0);
  openThePhoneAsk(engineWorker, 1);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.OpeningPhone } });
  engineWorker.sendToPage({
    kind: WorkerMessageKind.Progress,
    progress: { stage: Stage.PhoneRefused, failure: NAMED_REFUSAL, phoneMayShowInstallResult: false },
  });
  assert.equal(flow.connectScreen.value?.connecting, false);
  await flow.connect();
  assert.deepEqual(engineWorker.pageMessages.slice(1), [
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 },
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 1 },
  ]);
});

test("a phone the browser blocks shows the problem on the connect screen only and sends no phone", async (context) => {
  const { flow, usbSystem, engineWorker } = await flashRun(context);
  flow.riskAccepted.value = true;
  usbSystem.choose = blockedUsb;
  await flow.connect();
  assert.deepEqual(flow.connectFailure.value, phoneProblemFailure(PhoneProblem.NoWebUsb));
  assert.equal(flow.usbProblem.value, undefined);
  assert.equal(flow.connectScreen.value?.connecting, false);
  assert.equal(engineWorker.pageMessages.length, 1);
});

test("a phone that the run refuses shows the refusal and lets the person connect a phone again", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  askForThePhone(engineWorker);
  flow.riskAccepted.value = true;
  await flow.connect();
  takeThePhone(engineWorker, 0);
  openThePhoneAsk(engineWorker, 1);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.OpeningPhone } });
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.Checking } });
  engineWorker.sendToPage({
    kind: WorkerMessageKind.Progress,
    progress: { stage: Stage.PhoneRefused, failure: NAMED_REFUSAL, phoneMayShowInstallResult: false },
  });
  assert.equal(flow.phase.value, Phase.Running);
  assert.equal(flow.step.value, InstallStep.Phone);
  assert.deepEqual(flow.connectFailure.value, NAMED_FAILURE);
  assert.equal(flow.connectScreen.value?.connecting, false);
  await flow.connect();
  assert.equal(flow.connectFailure.value, undefined);
  takeThePhone(engineWorker, 1);
  assert.equal(flow.connectScreen.value?.connecting, true);
  assert.deepEqual(engineWorker.pageMessages.slice(1), [
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 },
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 1 },
  ]);
});

test("a phone refused with the zip as the way left shows the next step with the label of the zip way", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  engineWorker.sendToPage({
    kind: WorkerMessageKind.Progress,
    progress: {
      stage: Stage.PhoneRefused,
      failure: { cause: NAMED_FAILURE.cause, nextStep: { kind: RefusalNextStepKind.UseZip } },
      phoneMayShowInstallResult: false,
    },
  });
  assert.equal(flow.connectFailure.value?.cause, NAMED_FAILURE.cause);
  assert.ok(flow.connectFailure.value?.nextStep.includes(`"${METHODS[InstallMethod.Zip].label}"`));
});

test("a closed phone chooser sends no phone", async (context) => {
  const { flow, usbSystem, engineWorker } = await flashRun(context);
  flow.riskAccepted.value = true;
  usbSystem.choose = () => Promise.reject(new DOMException("No device was chosen.", UsbErrorName.NotFound));
  await flow.connect();
  assert.equal(flow.connectFailure.value, undefined);
  assert.equal(flow.connectScreen.value?.connecting, false);
  assert.equal(engineWorker.pageMessages.length, 1);
});

test("a failure of the phone chooser other than an unavailable phone is rethrown", async (context) => {
  const { flow, usbSystem } = await flashRun(context);
  flow.riskAccepted.value = true;
  const thrown = new TypeError("The filters cannot be read.");
  usbSystem.choose = () => Promise.reject(thrown);
  await assert.rejects(flow.connect(), thrown);
});

test("messages from the run fill the reports, and the installed phone ends the run", async (context) => {
  const { flow, engineWorker, page } = await flashRun(context);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.Sending, done: 1, total: 2 } });
  engineWorker.sendToPage({ kind: WorkerMessageKind.Retrying, failedAttempts: 2 });
  engineWorker.sendToPage({ kind: WorkerMessageKind.PhoneMessage, text: "erasing userdata" });
  assert.equal(flow.reports.failedAttempts, 2);
  assert.deepEqual(flow.reports.phoneMessages, ["erasing userdata"]);
  assert.equal(flow.writesToPhone.value, true);
  const end = { rebootUnconfirmed: "unknown command", filesKept: NAMED_FAILURE };
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.Done, ...end } });
  assert.equal(flow.phase.value, Phase.Installed);
  assert.deepEqual(flow.reports.end, end);
  assert.equal(flow.step.value, InstallStep.Done);
  assert.equal(flow.writesToPhone.value, false);
  assert.equal(engineWorker.stopped, true);
  assert.equal(page.asksBeforeLeaving(), false);
});

test("a failure in the run stops the run with that failure", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  engineWorker.sendToPage(RUN_STOPPED_BY_NAMED_FAILURE);
  assert.equal(flow.phase.value, Phase.Stopped);
  assert.deepEqual(flow.failure.value, NAMED_FAILURE);
  assert.equal(engineWorker.stopped, true);
});

test("an install whose engine worker meets the refused storage stops with the refused storage, and the engine worker gets its stop", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  engineWorker.sendToPage(RUN_STOPPED_BY_REFUSED_STORAGE);
  assert.deepEqual([flow.phase.value, flow.failure.value, engineWorker.stopped], [Phase.Stopped, storageRefused(), true]);
});

test("a crash in the run stops the run as a stopped page with the crash message", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  engineWorker.fail("The engine ran out of memory.");
  assert.equal(flow.phase.value, Phase.Stopped);
  assertStoppedBy(flow.failure.value, "The engine ran out of memory.");
});

test("files are asked for on the step of the build while other steps of the run go on, and the ask stays once the engine has them all", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  const progress = (report: Progress): void => {
    engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: report });
  };
  const steps = [flow.step.value];
  const asked = { file_name: "stock.zip", address: "https://firmware.example/stock.zip", sha256: "00", shown_size: "1 MB" };
  const awaiting = (state: AwaitedFileState): AskedGroupReport[] => [
    { asked: AskedFiles.StockFirmware, files: [{ file: asked, state }] },
  ];
  const checking = { pick: 0, name: "stock.zip", state: { kind: PickStateKind.Checking } };
  progress({ stage: Stage.ChoosingFiles, groups: awaiting({ kind: AwaitedFileStateKind.Open }), picks: [] });
  steps.push(flow.step.value);
  progress({ stage: Stage.FetchingFiles, partition: "system", done: 1, total: 4 });
  flow.pickFiles([new File([new Uint8Array([1])], "stock.zip")]);
  const checkingGroups = awaiting({ kind: AwaitedFileStateKind.Checking, picks: [0] });
  progress({ stage: Stage.ChoosingFiles, groups: checkingGroups, picks: [checking] });
  progress({ stage: Stage.CheckingPickedFile, pick: 0, done: 1, total: 4 });
  assert.deepEqual(flow.reports.fileWait, {
    groups: checkingGroups,
    picks: [checking],
    checked: { 0: { done: 1, total: 4 } },
  });
  const chosenGroups = awaiting({ kind: AwaitedFileStateKind.Chosen });
  progress({ stage: Stage.ChoosingFiles, groups: chosenGroups, picks: [] });
  progress({ stage: Stage.PickedFilesAccepted });
  steps.push(flow.step.value);
  assert.deepEqual(flow.reports.fileWait?.groups, chosenGroups);
  assert.deepEqual(steps, [InstallStep.Build, InstallStep.Build, InstallStep.Build]);
  assert.equal(flow.phase.value, Phase.Running);
});

test("a check report of a pick that is no longer on the pick screen changes nothing", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  const progress = (report: Progress): void => {
    engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: report });
  };
  progress({ stage: Stage.ChoosingFiles, groups: [{ asked: AskedFiles.StockFirmware, files: [] }], picks: [] });
  engineWorker.sendToPage({ kind: WorkerMessageKind.Retrying, failedAttempts: 2 });
  progress({ stage: Stage.CheckingPickedFile, pick: 0, done: 1, total: 4 });
  assert.equal(flow.reports.stage, Stage.ChoosingFiles);
  assert.equal(flow.reports.failedAttempts, 2);
  assert.deepEqual(flow.reports.fileWait?.checked, {});
  progress({ stage: Stage.PickedFilesAccepted });
  progress({ stage: Stage.CheckingPickedFile, pick: 0, done: 2, total: 4 });
  assert.equal(flow.reports.stage, Stage.PickedFilesAccepted);
});

test("a waiting step shows on its row the row of the step it waits for", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  const progress = (report: Progress): void => {
    engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: report });
  };
  progress({
    stage: Stage.Waiting,
    step: { kind: BuildStepKind.Image, partition: "vendor" },
    awaited: { kind: BuildStepKind.StockFirmware },
  });
  progress({
    stage: Stage.Waiting,
    step: { kind: BuildStepKind.ReadyMadeImages },
    awaited: { kind: BuildStepKind.Image, partition: "super_empty" },
  });
  progress({
    stage: Stage.Waiting,
    step: { kind: BuildStepKind.Image, partition: "system" },
    awaited: { kind: BuildStepKind.ReleaseFiles },
  });
  progress({
    stage: Stage.Waiting,
    step: { kind: BuildStepKind.Zip },
    awaited: { kind: BuildStepKind.Image, partition: "system" },
  });
  assert.deepEqual(flow.reports.images, {
    vendor: { ...NO_IMAGE_REPORTS, image: { stage: Stage.Waiting, awaited: { kind: BuildStepKind.StockFirmware } } },
    system: { ...NO_IMAGE_REPORTS, image: { stage: Stage.Waiting, awaited: { kind: BuildStepKind.ReleaseFiles } } },
  });
  assert.deepEqual(flow.reports.shipped, {
    stage: Stage.Waiting,
    awaited: { kind: BuildStepKind.Image, partition: "super_empty" },
  });
  assert.deepEqual(flow.reports.packageAwaited, { kind: BuildStepKind.Image, partition: "system" });
  assert.equal(flow.step.value, InstallStep.Build);
});

test("a step whose wait ended shows on its row that no wait is left", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  const progress = (report: Progress): void => {
    engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: report });
  };
  const step = { kind: BuildStepKind.Image, partition: "vendor" } as const;
  progress({ stage: Stage.Waiting, step, awaited: { kind: BuildStepKind.StockFirmware } });
  progress({ stage: Stage.Waiting, step, awaited: undefined });
  assert.deepEqual(flow.reports.images, { vendor: { ...NO_IMAGE_REPORTS, image: { stage: Stage.Waiting, awaited: undefined } } });
});

test("picked files and a phone chosen again go to the running install", async (context) => {
  const { flow, usbSystem, engineWorker } = await flashRun(context);
  const files = [new File([new Uint8Array([1])], "stock.zip")];
  flow.pickFiles(files);
  usbSystem.choose = () => Promise.resolve(fastbootPhone(OTHER_PHONE));
  await flow.choosePhoneAgain();
  assert.deepEqual(engineWorker.pageMessages.slice(1), [
    { kind: PageMessageKind.FilesPicked, files },
    { kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 0 },
  ]);
});

test("choosing the phone again before the run takes the chosen phone sends no second phone, also while the run reports", async (context) => {
  const { flow, usbSystem, engineWorker } = await flashRun(context);
  usbSystem.choose = () => Promise.resolve(fastbootPhone(OTHER_PHONE));
  const restarting: Progress = { stage: Stage.PhoneRestarting, into: PhoneMode.Fastbootd };
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: restarting });
  await Promise.all([flow.choosePhoneAgain(), flow.choosePhoneAgain()]);
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: restarting });
  await flow.choosePhoneAgain();
  assert.deepEqual(engineWorker.pageMessages.slice(1), [{ kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 0 }]);
  takeThePhone(engineWorker, 0);
  openThePhoneAsk(engineWorker, 1);
  await flow.choosePhoneAgain();
  assert.deepEqual(engineWorker.pageMessages.slice(1), [
    { kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 0 },
    { kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 1 },
  ]);
});

test("a phone chosen again after the run gave up the wait goes with the number of that wait, and choosing the phone again goes with the number of the phone ask that the run opened next", async (context) => {
  const { flow, usbSystem, engineWorker } = await flashRun(context);
  let closeChooser: ((chosen: UsbDeviceDouble) => void) | undefined;
  usbSystem.choose = () =>
    new Promise((resolve) => {
      closeChooser = resolve;
    });
  const choosing = flow.choosePhoneAgain();
  await flow.choosePhoneAgain();
  assert.equal(usbSystem.requestedFilters.length, 1);
  giveUpThePhoneAsk(engineWorker, 0);
  openThePhoneAsk(engineWorker, 1);
  await waitForEventLoopTurn();
  closeChooser?.(fastbootPhone(OTHER_PHONE));
  await choosing;
  usbSystem.choose = () => Promise.resolve(fastbootPhone());
  await flow.choosePhoneAgain();
  assert.deepEqual(engineWorker.pageMessages.slice(1), [
    { kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 0 },
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 1 },
  ]);
});

test("choosing the phone again when the browser blocks it shows the problem and sends no phone", async (context) => {
  const { flow, usbSystem, engineWorker } = await flashRun(context);
  usbSystem.choose = blockedUsb;
  await flow.choosePhoneAgain();
  assert.deepEqual(flow.connectFailure.value, phoneProblemFailure(PhoneProblem.NoWebUsb));
  assert.equal(engineWorker.pageMessages.length, 1);
});

test("a failure of choosing the phone again goes once the phone check reports the phone back", async (context) => {
  const { flow, usbSystem, engineWorker } = await flashRun(context);
  engineWorker.sendToPage({
    kind: WorkerMessageKind.Progress,
    progress: { stage: Stage.PhoneRestarting, into: PhoneMode.Fastbootd },
  });
  usbSystem.choose = blockedUsb;
  await flow.choosePhoneAgain();
  engineWorker.sendToPage({
    kind: WorkerMessageKind.Progress,
    progress: {
      stage: Stage.PhoneChecked,
      verdict: CheckVerdict.Passed,
      reading: { check: PhoneCheckKind.Fastbootd, isUserspace: { kind: UserspaceReadingKind.Yes } },
    },
  });
  assert.equal(flow.connectFailure.value, undefined);
});

test("reporting that the phone did not come back goes to the running install", async (context) => {
  const { flow, engineWorker } = await flashRun(context);
  engineWorker.sendToPage({
    kind: WorkerMessageKind.Progress,
    progress: { stage: Stage.PhoneRestarting, into: PhoneMode.Fastbootd },
  });
  flow.reportPhoneNotBack();
  assert.deepEqual(engineWorker.pageMessages.slice(1), [{ kind: PageMessageKind.PhoneNotBack }]);
});

test("choosing the phone again with the chooser closed sends no phone", async (context) => {
  const { flow, usbSystem, engineWorker } = await flashRun(context);
  usbSystem.choose = () => Promise.reject(new DOMException("No device was chosen.", UsbErrorName.NotFound));
  await flow.choosePhoneAgain();
  assert.equal(flow.connectFailure.value, undefined);
  assert.equal(engineWorker.pageMessages.length, 1);
});

test("cancelling an install ends it and goes back to the releases with the risk no longer accepted", async (context) => {
  const { flow, engineWorker, page } = await flashRun(context);
  askForThePhone(engineWorker);
  flow.riskAccepted.value = true;
  flow.cancel();
  assert.equal(engineWorker.stopped, true);
  assert.equal(flow.phase.value, Phase.Choosing);
  assert.equal(flow.method.value, InstallMethod.Zip);
  assert.equal(flow.riskAccepted.value, false);
  assert.equal(page.asksBeforeLeaving(), false);
});

test("cancelling a zip ends it and goes back to the releases with the risk no longer accepted", async (context) => {
  const { flow, workers } = flowOnPage(context);
  await flow.start();
  await keptDownloadsShown(flow, { kind: KeptDownloadsStateKind.None });
  flow.riskAccepted.value = true;
  await flow.saveZip();
  flow.cancel();
  const ofEndedSession = [...workers.all];
  await endStoppedEngines(workers);
  assert.deepEqual(rolesOfWorkersNotEnded(ofEndedSession), []);
  assert.equal(flow.phase.value, Phase.Choosing);
  assert.equal(flow.riskAccepted.value, false);
});

test("starting again after a stopped install runs the install of the release again", async (context) => {
  const { flow, engineWorker, workers } = await flashRun(context);
  engineWorker.sendToPage(RUN_STOPPED_BY_NAMED_FAILURE);
  flow.startAgain();
  await reachedPhase(flow, Phase.Running);
  const [, again] = workers.engines();
  assert.ok(again !== undefined);
  const start = await again.firstPageMessage();
  assert.deepEqual([start.kind, start.kind === PageMessageKind.Install && start.releaseTag], [
    PageMessageKind.Install,
    RELEASE.tag,
  ]);
  assert.equal(flow.method.value, InstallMethod.Flash);
});

test("starting again after a stopped zip goes back to the releases with the risk no longer accepted", async (context) => {
  const { flow, workers } = flowOnPage(context);
  await flow.start();
  flow.riskAccepted.value = true;
  await flow.saveZip();
  workers.engine().sendToPage(RUN_STOPPED_BY_NAMED_FAILURE);
  flow.startAgain();
  assert.equal(flow.phase.value, Phase.Choosing);
  assert.equal(flow.method.value, InstallMethod.Zip);
  assert.equal(flow.riskAccepted.value, false);
});

test("ending the session ends the run and removes the leave prompt, and the phase stays", async (context) => {
  const { flow, engineWorker, page } = await flashRun(context);
  flow.endSession();
  assert.equal(engineWorker.stopped, true);
  assert.equal(page.asksBeforeLeaving(), false);
  assert.equal(flow.phase.value, Phase.Running);
});

test("the release list reads the kept size on page start and again each time the flow comes back to it", async (context) => {
  const { flow } = flowOnPage(context);
  await flow.start();
  await keptDownloadsShown(flow, { kind: KeptDownloadsStateKind.None });
  await flow.saveZip();
  await writeStoredFile(await createPackageFile(`${RELEASE.build}.zip`), new Uint8Array(300));
  flow.cancel();
  await keptDownloadsShown(flow, { kind: KeptDownloadsStateKind.Kept, size: 300 });
});
