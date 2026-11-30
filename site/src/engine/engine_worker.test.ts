// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { BytesFile, provideFileReaderSync } from "../browser_doubles/file_reader_sync.ts";
import { threadPort } from "../browser_doubles/message_channels.ts";
import {
  EntryOperation,
  FileLock,
  OriginPrivateFiles,
  ROOMY_QUOTA,
  entryNames,
  fileUnlocked,
  heldFileRefusal,
  provideOriginPrivateFiles,
  readStoredFile,
  writeStoredFile,
} from "../browser_doubles/origin_private_files.ts";
import {
  OTHER_PHONE,
  OTHER_PHONE_ID,
  PHONE_ID,
  UsbSystemDouble,
  adbPhone,
  fastbootPhone,
} from "../browser_doubles/web_usb.ts";
import { WorkerScopeDouble } from "../browser_doubles/web_workers.ts";
import { COMPILED_ENGINE } from "../engine_doubles/compiled_engine.ts";
import { CpuEngineDouble, cpuWorkerPort } from "../engine_doubles/cpu_worker_double.ts";
import { RELEASE_TAG, linkOf, openChosenPhone, openingOfReturned } from "../engine_doubles/contract_fixtures.ts";
import { servedStoredFilesPort, storedFilesChannel } from "../engine_doubles/served_stored_files.ts";
import { InstallStore, RUN_RECORD_FILE, createPackageFile, storedPackageName } from "../store/install_store.ts";
import { FileChoice, type PackageFile } from "../store/package_file.ts";
import { StorageRefusedError } from "../store/storage_refused_error.ts";
import { StoredFileClientClosedError } from "../store/stored_file_client.ts";
import type { StoredFilePort } from "../store/stored_file_exchange.ts";
import { answerStoredFilesOn } from "../store/stored_file_owner.ts";
import { StoredFilesUnavailable } from "../store/stored_files_unavailable.ts";
import type {
  InstallFailure,
  InstallPage,
  PackagePage,
  PhoneReopening,
  Progress,
  SideloadPage,
} from "../wasm/contract.ts";
import { AskedFiles, ChunkOperationKind, ReopeningKind, Stage } from "../wasm/contract_constants.ts";
import { runEngineWorker, type EngineWorkerExports, type EngineWorkerScope } from "./engine_worker.ts";
import type { InitEngine } from "./load_once.ts";
import {
  PageMessageKind,
  UnreadableMessageError,
  WorkerMessageKind,
  type PageMessage,
  type WorkerMessage,
} from "./messages.ts";
import { ThrownCauseKind, type ReportedError } from "./reported_error.ts";
import { RunStopKind } from "./run_stop.ts";

const NAMED_FAILURE: InstallFailure = {
  cause: "The release does not include a build for this phone.",
  nextStep: "Pick another release.",
};
const STORED = new Uint8Array([9, 9, 9]);
const INSTALLED: Progress = { stage: Stage.Done, rebootUnconfirmed: undefined, filesKept: undefined };
const ENDED: WorkerMessage = { kind: WorkerMessageKind.Ended };

function phoneAskOpened(ask: number): WorkerMessage {
  return { kind: WorkerMessageKind.PhoneAskOpened, ask };
}

function phoneTaken(ask: number): WorkerMessage {
  return { kind: WorkerMessageKind.PhoneTaken, ask };
}

function phoneAskGivenUp(ask: number): WorkerMessage {
  return { kind: WorkerMessageKind.PhoneAskGivenUp, ask };
}

function progress(reported: Progress): WorkerMessage {
  return { kind: WorkerMessageKind.Progress, progress: reported };
}

function runFailed(failure: InstallFailure): WorkerMessage {
  return { kind: WorkerMessageKind.RunStopped, stop: { kind: RunStopKind.Failed, failure } };
}

function runThrown(error: ReportedError): WorkerMessage {
  return { kind: WorkerMessageKind.RunStopped, stop: { kind: RunStopKind.Thrown, cause: { kind: ThrownCauseKind.Error, error } } };
}

async function assertPostedNext(scope: EngineWorkerScopeDouble, expected: WorkerMessage[]): Promise<void> {
  const posted: WorkerMessage[] = [];
  while (posted.length < expected.length) posted.push(await scope.nextPosted());
  assert.deepEqual(posted, expected);
}

class EngineWorkerScopeDouble extends WorkerScopeDouble<WorkerMessage> implements EngineWorkerScope {
  readonly navigator: object;

  constructor(usb: UsbSystemDouble) {
    super();
    this.navigator = { usb };
  }
}

interface EngineStandIns {
  init?: InitEngine;
  install?: (page: InstallPage, releaseTag: string) => Promise<void>;
  savePackage?: (page: PackagePage, releaseTag: string) => Promise<void>;
  sideloadPackage?: (page: SideloadPage, releaseTag: string) => Promise<void>;
  sideloadSavedPackage?: (page: SideloadPage, zip: File) => Promise<void>;
}

async function workerOnUsb(usb: UsbSystemDouble, standIns: EngineStandIns): Promise<EngineWorkerScopeDouble> {
  const scope = new EngineWorkerScopeDouble(usb);
  const engine: EngineWorkerExports = {
    init: standIns.init ?? (() => Promise.resolve()),
    install: standIns.install ?? (() => Promise.reject(new Error("The test does not run an install."))),
    savePackage: standIns.savePackage ?? (() => Promise.reject(new Error("The test does not save a package."))),
    sideloadPackage:
      standIns.sideloadPackage ?? (() => Promise.reject(new Error("The test does not sideload a package."))),
    sideloadSavedPackage:
      standIns.sideloadSavedPackage ??
      (() => Promise.reject(new Error("The test does not sideload a saved package."))),
    pauseBeforeRetry: () => undefined,
  };
  runEngineWorker(scope, engine);
  assert.deepEqual(await scope.nextPosted(), phoneAskOpened(0));
  return scope;
}

function installWorker(
  context: TestContext,
  usb: UsbSystemDouble,
  standIns: EngineStandIns,
): Promise<EngineWorkerScopeDouble> {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  return workerOnUsb(usb, standIns);
}

function storedFilesPort(context: TestContext): MessagePort {
  return storedFilesChannel(context).port2;
}

function install(context: TestContext): PageMessage {
  return {
    kind: PageMessageKind.Install,
    releaseTag: RELEASE_TAG,
    engine: COMPILED_ENGINE,
    cpuPorts: [],
    storedFiles: storedFilesPort(context),
  };
}

test("an install loads the engine compiled on the page, then runs it on the release and opens the phone once the page chose it, which the page learns together with the next phone ask that is open", async (context) => {
  const phone = fastbootPhone();
  let loaded: WebAssembly.Module | undefined;
  const ran: { loaded: WebAssembly.Module | undefined; releaseTag: string }[] = [];
  const scope = await installWorker(context, new UsbSystemDouble([phone]), {
    init: (engine) => {
      loaded = engine;
      return Promise.resolve();
    },
    install: async (page, releaseTag) => {
      ran.push({ loaded, releaseTag });
      await linkOf(await openChosenPhone(page)).send(new Uint8Array([1]));
      page.report(INSTALLED);
    },
  });
  scope.receive(install(context));
  await waitForEventLoopTurn();
  assert.deepEqual(ran, [{ loaded: COMPILED_ENGINE, releaseTag: RELEASE_TAG }]);
  assert.equal(phone.opened, false);
  scope.receive({ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 });
  await assertPostedNext(scope, [phoneTaken(0), phoneAskOpened(1), progress(INSTALLED)]);
  assert.deepEqual(phone.sent.map(({ bytes }) => [...bytes]), [[1]]);
});

function sideload(context: TestContext): PageMessage {
  return {
    kind: PageMessageKind.Sideload,
    releaseTag: RELEASE_TAG,
    engine: COMPILED_ENGINE,
    cpuPorts: [],
    storedFiles: storedFilesPort(context),
  };
}

test("a sideload opens the adb interface of each phone chosen on the page once the run asks for a phone, tells the page of each and of the phone ask opened after it, and closes the last one when the run ends", async (context) => {
  const phone = adbPhone();
  const other = adbPhone(OTHER_PHONE);
  const ran: string[] = [];
  const scope = await installWorker(context, new UsbSystemDouble([phone, other]), {
    sideloadPackage: async (page, releaseTag) => {
      ran.push(releaseTag);
      await linkOf(await openChosenPhone(page)).send(new Uint8Array([1]));
      await linkOf(await openChosenPhone(page)).send(new Uint8Array([2]));
      page.report({ stage: Stage.SideloadEnded, filesKept: undefined });
    },
  });
  scope.receive(sideload(context));
  scope.receive({ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 });
  await waitForEventLoopTurn();
  scope.receive({ kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 1 });
  await assertPostedNext(scope, [
    phoneTaken(0),
    phoneAskOpened(1),
    phoneTaken(1),
    phoneAskOpened(2),
    progress({ stage: Stage.SideloadEnded, filesKept: undefined }),
  ]);
  assert.deepEqual(ran, [RELEASE_TAG]);
  assert.deepEqual(
    [phone.sent.map(({ bytes }) => [...bytes]), other.sent.map(({ bytes }) => [...bytes])],
    [[[1]], [[2]]],
  );
  assert.equal(phone.opened, false);
  await other.closed();
});

test("a sideload of a saved zip hands that zip to the engine, opens the adb interface of the phone chosen and closes it when the run ends", async (context) => {
  const phone = adbPhone();
  const zip = new File([new Uint8Array([7])], "package.zip");
  const sent: File[] = [];
  const scope = await installWorker(context, new UsbSystemDouble([phone]), {
    sideloadSavedPackage: async (page, saved) => {
      sent.push(saved);
      await linkOf(await openChosenPhone(page)).send(new Uint8Array([7]));
      page.report({ stage: Stage.SideloadEnded, filesKept: undefined });
    },
  });
  scope.receive({
    kind: PageMessageKind.SideloadSavedPackage,
    zip,
    engine: COMPILED_ENGINE,
    cpuPorts: [],
    storedFiles: storedFilesPort(context),
  });
  scope.receive({ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 });
  await assertPostedNext(scope, [
    phoneTaken(0),
    phoneAskOpened(1),
    progress({ stage: Stage.SideloadEnded, filesKept: undefined }),
  ]);
  assert.deepEqual(sent, [zip]);
  assert.deepEqual(phone.sent.map(({ bytes }) => [...bytes]), [[7]]);
  await phone.closed();
});

test("a sideload failure from the engine goes to the page as it is", async (context) => {
  const scope = await installWorker(context, new UsbSystemDouble([]), { sideloadPackage: () => Promise.reject(NAMED_FAILURE) });
  scope.receive(sideload(context));
  assert.deepEqual(await scope.nextPosted(), runFailed(NAMED_FAILURE));
});

test("a page message that the worker cannot read makes the worker throw, and no run starts", async () => {
  let runs = 0;
  const scope = await workerOnUsb(new UsbSystemDouble([]), {
    install: () => {
      runs += 1;
      return Promise.resolve();
    },
  });
  assert.throws(() => {
    scope.receive({ kind: PageMessageKind.Install, releaseTag: RELEASE_TAG });
  }, UnreadableMessageError);
  await waitForEventLoopTurn();
  assert.equal(runs, 0);
});

test("an install failure from the engine goes to the page as it is", async (context) => {
  const scope = await installWorker(context, new UsbSystemDouble([]), { install: () => Promise.reject(NAMED_FAILURE) });
  scope.receive(install(context));
  assert.deepEqual(await scope.nextPosted(), runFailed(NAMED_FAILURE));
});

test("any other failure, also one while the engine loads, goes to the page as a stopped page", async (context) => {
  const thrown = new TypeError("The engine cannot read the page.");
  const failedRun = await installWorker(context, new UsbSystemDouble([]), { install: () => Promise.reject(thrown) });
  const failedLoad = await workerOnUsb(new UsbSystemDouble([]), { init: () => Promise.reject(thrown) });
  failedRun.receive(install(context));
  failedLoad.receive(install(context));
  const stopped = runThrown({ name: thrown.name, message: thrown.message });
  assert.deepEqual([await failedRun.nextPosted(), await failedLoad.nextPosted()], [stopped, stopped]);
});

test("a run in a browser that refuses the page its storage fails with the refused storage at its run record, before the engine runs", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA).rejectGetDirectory(context);
  const scope = await workerOnUsb(new UsbSystemDouble([]), {});
  scope.receive(install(context));
  assert.deepEqual(await scope.nextPosted(), {
    kind: WorkerMessageKind.RunStopped,
    stop: { kind: RunStopKind.StoredFilesUnavailable, reason: StoredFilesUnavailable.StorageRefused },
  });
});

test("a refusal of storage that comes after the run record is open reaches the engine as a stored-file call rejected with the refused storage, and the run ends with the outcome of the engine, not as the refused storage", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  let creation: Promise<void> | undefined;
  const scope = await workerOnUsb(new UsbSystemDouble([]), {
    install: (page) => {
      files.rejectGetDirectory(context);
      creation = page.createFile("boot.img", 2);
      return creation.catch(() => Promise.reject(NAMED_FAILURE));
    },
  });
  scope.receive({ ...install(context), storedFiles: servedStoredFilesPort(context) });
  const posted = await scope.nextPosted();
  assert.ok(creation !== undefined);
  await assert.rejects(creation, StorageRefusedError);
  assert.deepEqual(posted, runFailed(NAMED_FAILURE));
  scope.receive({ kind: PageMessageKind.Stop });
  await waitForEventLoopTurn();
  assert.deepEqual([scope.unread(), scope.closed], [[ENDED], true]);
});

test("files picked on the page while the run waits for them go to the run", async (context) => {
  provideFileReaderSync(context);
  const read: number[][] = [];
  const asking = progress({ stage: Stage.ChoosingFiles, groups: [{ asked: AskedFiles.StockFirmware, files: [] }], picks: [] });
  const scope = await installWorker(context, new UsbSystemDouble([]), {
    install: async (page) => {
      page.report({ stage: Stage.ChoosingFiles, groups: [{ asked: AskedFiles.StockFirmware, files: [] }], picks: [] });
      for (const { file } of await page.pickedFiles()) {
        const picked = page.readFile(file);
        read.push([...picked.read(0, picked.size())]);
      }
      page.report(INSTALLED);
    },
  });
  scope.receive(install(context));
  assert.deepEqual(await scope.nextPosted(), asking);
  scope.receive({ kind: PageMessageKind.FilesPicked, files: [new BytesFile(new Uint8Array([5, 6]), "stock.zip")] });
  assert.deepEqual(await scope.nextPosted(), progress(INSTALLED));
  assert.deepEqual(read, [[5, 6]]);
});

test("files picked on the page before the run asks for them go to its next ask", async (context) => {
  provideFileReaderSync(context);
  const picked: string[] = [];
  const scope = await installWorker(context, new UsbSystemDouble([]), {
    install: async (page) => {
      picked.push(...(await page.pickedFiles()).map(({ name }) => name));
      page.report(INSTALLED);
    },
  });
  scope.receive(install(context));
  scope.receive({ kind: PageMessageKind.FilesPicked, files: [new BytesFile(new Uint8Array([1]), "older.zip")] });
  scope.receive({ kind: PageMessageKind.FilesPicked, files: [new BytesFile(new Uint8Array([1]), "stock.zip")] });
  assert.deepEqual(await scope.nextPosted(), progress(INSTALLED));
  assert.deepEqual(picked, ["stock.zip"]);
});

test("a phone chosen again on the page before the run reopens the phone is the phone that the run reopens, and the page learns that the run took it", async (context) => {
  const phone = fastbootPhone();
  const other = fastbootPhone(OTHER_PHONE);
  const scope = await installWorker(context, new UsbSystemDouble([phone, other]), {
    install: async (page) => {
      linkOf(await openChosenPhone(page));
      scope.receive({ kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 1 });
      await linkOf(openingOfReturned(await page.reopenPhone())).send(new Uint8Array([3]));
      page.report(INSTALLED);
    },
  });
  scope.receive(install(context));
  scope.receive({ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 });
  await assertPostedNext(scope, [phoneTaken(0), phoneAskOpened(1), phoneTaken(1), phoneAskOpened(2), progress(INSTALLED)]);
  assert.deepEqual(other.sent.map(({ bytes }) => [...bytes]), [[3]]);
});

test("a phone chosen again for the reopen after the one that the phone ended by coming back by itself is the phone that reopen opens, and the page learns which ask the run gave up", async (context) => {
  const phone = fastbootPhone();
  const other = fastbootPhone(OTHER_PHONE);
  const usb = new UsbSystemDouble([phone, other]);
  const scope: EngineWorkerScopeDouble = await installWorker(context, usb, {
    install: async (page) => {
      linkOf(await openChosenPhone(page));
      const reopened = page.reopenPhone();
      await phone.closed();
      usb.unplug(phone);
      usb.plug(fastbootPhone());
      linkOf(openingOfReturned(await reopened));
      scope.receive({ kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 2 });
      await linkOf(openingOfReturned(await page.reopenPhone())).send(new Uint8Array([4]));
      page.report(INSTALLED);
    },
  });
  scope.receive(install(context));
  scope.receive({ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 });
  await assertPostedNext(scope, [
    phoneTaken(0),
    phoneAskOpened(1),
    phoneAskGivenUp(1),
    phoneAskOpened(2),
    phoneTaken(2),
    phoneAskOpened(3),
    progress(INSTALLED),
  ]);
  assert.deepEqual(other.sent.map(({ bytes }) => [...bytes]), [[4]]);
});

test("a report on the page that the phone did not come back ends the reopen that waits, and a report while no reopen waits does nothing", async (context) => {
  const phone = fastbootPhone();
  const other = fastbootPhone(OTHER_PHONE);
  const ended: PhoneReopening[] = [];
  const scope: EngineWorkerScopeDouble = await installWorker(context, new UsbSystemDouble([phone, other]), {
    install: async (page) => {
      linkOf(await openChosenPhone(page));
      scope.receive({ kind: PageMessageKind.PhoneNotBack });
      const reopened = page.reopenPhone();
      scope.receive({ kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 1 });
      await linkOf(openingOfReturned(await reopened)).send(new Uint8Array([6]));
      const reopenedAgain = page.reopenPhone();
      await other.closed();
      await waitForEventLoopTurn();
      scope.receive({ kind: PageMessageKind.PhoneNotBack });
      ended.push(await reopenedAgain);
      page.report(INSTALLED);
    },
  });
  scope.receive(install(context));
  scope.receive({ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 });
  await assertPostedNext(scope, [
    phoneTaken(0),
    phoneAskOpened(1),
    phoneTaken(1),
    phoneAskOpened(2),
    phoneAskGivenUp(2),
    phoneAskOpened(3),
    progress(INSTALLED),
  ]);
  assert.deepEqual(other.sent.map(({ bytes }) => [...bytes]), [[6]]);
  assert.deepEqual(ended, [{ [ReopeningKind.DidNotComeBack]: {} }]);
});

test("a phone chosen for a reopen that the phone ended by coming back by itself is never opened by a later reopen", async (context) => {
  const phone = fastbootPhone();
  const other = fastbootPhone(OTHER_PHONE);
  const usb = new UsbSystemDouble([phone, other]);
  const back = fastbootPhone();
  const backAgain = fastbootPhone();
  const scope: EngineWorkerScopeDouble = await installWorker(context, usb, {
    install: async (page) => {
      linkOf(await openChosenPhone(page));
      const reopened = page.reopenPhone();
      await phone.closed();
      usb.unplug(phone);
      usb.plug(back);
      linkOf(openingOfReturned(await reopened));
      scope.receive({ kind: PageMessageKind.PhoneChosen, phone: OTHER_PHONE_ID, ask: 1 });
      const reopenedAgain = page.reopenPhone();
      await waitForEventLoopTurn();
      scope.receive({ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 2 });
      await waitForEventLoopTurn();
      usb.unplug(back);
      usb.plug(backAgain);
      await linkOf(openingOfReturned(await reopenedAgain)).send(new Uint8Array([5]));
      page.report(INSTALLED);
    },
  });
  scope.receive(install(context));
  scope.receive({ kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 });
  await assertPostedNext(scope, [
    phoneTaken(0),
    phoneAskOpened(1),
    phoneAskGivenUp(1),
    phoneAskOpened(2),
    phoneTaken(2),
    phoneAskOpened(3),
    progress(INSTALLED),
  ]);
  assert.deepEqual(other.sent, []);
  assert.deepEqual(back.sent, []);
  assert.deepEqual(backAgain.sent.map(({ bytes }) => [...bytes]), [[5]]);
});

interface StoredPackage {
  files: OriginPrivateFiles;
  folder: FileSystemDirectoryHandle;
  file: FileSystemFileHandle;
}

// The file holds STORED before the save starts.
async function storedPackage(context: TestContext): Promise<StoredPackage> {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const folder = files.root;
  const file = await folder.getFileHandle("package.zip", { create: true });
  await writeStoredFile(file, STORED);
  return { files, folder, file };
}

async function saveOnFile(
  context: TestContext,
  target: PackageFile,
  savePackage: (page: PackagePage, releaseTag: string) => Promise<void>,
): Promise<EngineWorkerScopeDouble> {
  const cpuPorts = [cpuWorkerPort(context, new CpuEngineDouble())];
  const scope = await workerOnUsb(new UsbSystemDouble([]), {
    // An open port could still deliver a message, so the event loop of the test can become idle only once the ports
    // close.
    savePackage: async (page, releaseTag) => {
      try {
        await savePackage(page, releaseTag);
      } finally {
        for (const port of cpuPorts) port.close();
      }
    },
  });
  scope.receive({
    kind: PageMessageKind.SavePackage,
    target,
    releaseTag: RELEASE_TAG,
    engine: COMPILED_ENGINE,
    cpuPorts,
    storedFiles: storedFilesPort(context),
  });
  return scope;
}

async function bytesOfSavedZip(scope: EngineWorkerScopeDouble): Promise<Uint8Array | undefined> {
  const posted = await scope.nextPosted();
  assert.ok(posted.kind === WorkerMessageKind.PackageSaved);
  assert.deepEqual(posted.progress, { stage: Stage.PackageSaved, filesKept: undefined });
  return posted.storedZip === undefined ? undefined : new Uint8Array(await posted.storedZip.arrayBuffer());
}

test("saving a package runs the engine on the release, compresses on the given ports and writes the chosen file, which reaches the page as saved without a stored zip even where page storage holds it", async (context) => {
  const saved: string[] = [];
  const storedNames: (string | undefined)[] = [];
  const { folder, file } = await storedPackage(context);
  const scope = await saveOnFile(context, { kind: FileChoice.Chosen, file }, async (page, releaseTag) => {
    saved.push(releaseTag);
    storedNames.push(page.storedPackageName());
    const compressedBytes = await page.compressChunk(ChunkOperationKind.ReplaceXz, new Uint8Array([1, 2, 3]));
    await page.writePackage(new Uint8Array(compressedBytes));
    await page.closePackage();
    page.report({ stage: Stage.PackageSaved, filesKept: undefined });
  });
  assert.equal(await bytesOfSavedZip(scope), undefined);
  assert.deepEqual(saved, [RELEASE_TAG]);
  assert.deepEqual(storedNames, ["package.zip"]);
  assert.deepEqual(await readStoredFile(folder, "package.zip"), new Uint8Array([3, 2, 1]));
});

test("a failed save goes to the page and aborts the package, which leaves the file as it was", async (context) => {
  const { folder, file } = await storedPackage(context);
  const scope = await saveOnFile(context, { kind: FileChoice.Chosen, file }, async (page) => {
    await page.writePackage(new Uint8Array([1]));
    throw NAMED_FAILURE;
  });
  assert.deepEqual(await scope.nextPosted(), runFailed(NAMED_FAILURE));
  await fileUnlocked(file);
  assert.deepEqual(await readStoredFile(folder, "package.zip"), STORED);
});

test("a save whose file cannot be written goes to the page as a stopped page, and the engine does not run", async (context) => {
  const { file } = await storedPackage(context);
  assert.ok(file.createSyncAccessHandle !== undefined);
  const handle = await file.createSyncAccessHandle();
  let saves = 0;
  const scope = await workerOnUsb(new UsbSystemDouble([]), {
    savePackage: () => {
      saves += 1;
      return Promise.resolve();
    },
  });
  scope.receive({
    kind: PageMessageKind.SavePackage,
    target: { kind: FileChoice.Chosen, file },
    releaseTag: RELEASE_TAG,
    engine: COMPILED_ENGINE,
    cpuPorts: [],
    storedFiles: storedFilesPort(context),
  });
  const refusal = heldFileRefusal(file.name, FileLock.AccessHandle);
  assert.deepEqual(await scope.nextPosted(), runThrown({ name: refusal.name, message: refusal.message }));
  assert.equal(saves, 0);
  handle.close();
});

test("a package kept in page storage is created by the worker once the run starts, in place of a package that an earlier run left", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const earlier = await createPackageFile("earlier.zip");
  const scope = await saveOnFile(context, { kind: FileChoice.Stored, name: "package.zip" }, async (page) => {
    await page.writePackage(new Uint8Array([1, 2]));
    await page.closePackage();
    page.report({ stage: Stage.PackageSaved, filesKept: undefined });
  });
  assert.deepEqual(await bytesOfSavedZip(scope), new Uint8Array([1, 2]));
  assert.equal(await storedPackageName(earlier), undefined);
});

test("a stop that comes while a saved run removes its run record closes the worker only once the record is gone", async (context) => {
  const { files, folder, file } = await storedPackage(context);
  const removal = files.hold(EntryOperation.RemoveEntry, RUN_RECORD_FILE);
  const scope = await saveOnFile(context, { kind: FileChoice.Chosen, file }, async (page) => {
    await page.closePackage();
  });
  await removal.whenReached();
  scope.receive({ kind: PageMessageKind.Stop });
  await waitForEventLoopTurn();
  const closedWhileRemoving = scope.closed;
  removal.release();
  await waitForEventLoopTurn();
  assert.deepEqual([closedWhileRemoving, scope.closed, await entryNames(folder)], [false, true, ["package.zip"]]);
});

test("a stop that comes while the run opens its run record closes the worker only once the record is gone", async (context) => {
  const { files, folder, file } = await storedPackage(context);
  const opening = files.hold(EntryOperation.GetFileHandle, RUN_RECORD_FILE);
  const scope = await saveOnFile(context, { kind: FileChoice.Chosen, file }, async (page) => {
    await page.closePackage();
  });
  await opening.whenReached();
  scope.receive({ kind: PageMessageKind.Stop });
  await waitForEventLoopTurn();
  const closedWhileOpening = scope.closed;
  opening.release();
  await waitForEventLoopTurn();
  assert.deepEqual([closedWhileOpening, scope.closed, await entryNames(folder)], [false, true, ["package.zip"]]);
});

// The double refuses to remove a file with an open access handle, as Chromium does.
async function keepRunRecordOpen(files: OriginPrivateFiles): Promise<FileSystemSyncAccessHandle> {
  const record = await files.root.getFileHandle(RUN_RECORD_FILE);
  assert.ok(record.createSyncAccessHandle !== undefined);
  return record.createSyncAccessHandle();
}

test("a run record that cannot be removed after a run that succeeded reaches the page once, as the failure of the run", async (context) => {
  const { files, file } = await storedPackage(context);
  const removal = files.hold(EntryOperation.RemoveEntry, RUN_RECORD_FILE);
  const scope = await saveOnFile(context, { kind: FileChoice.Chosen, file }, async (page) => {
    await page.closePackage();
  });
  await removal.whenReached();
  const open = await keepRunRecordOpen(files);
  removal.release();
  const refusal = heldFileRefusal(RUN_RECORD_FILE, FileLock.AccessHandle);
  assert.deepEqual(await scope.nextPosted(), runThrown({ name: refusal.name, message: refusal.message }));
  scope.receive({ kind: PageMessageKind.Stop });
  await waitForEventLoopTurn();
  open.close();
  assert.deepEqual([scope.unread(), scope.closed], [[ENDED], true]);
});

test("a run record that cannot be removed after a run that failed leaves only the failure of the run", async (context) => {
  const { files, file } = await storedPackage(context);
  const removal = files.hold(EntryOperation.RemoveEntry, RUN_RECORD_FILE);
  const scope = await saveOnFile(context, { kind: FileChoice.Chosen, file }, () => Promise.reject(NAMED_FAILURE));
  assert.deepEqual(await scope.nextPosted(), runFailed(NAMED_FAILURE));
  await removal.whenReached();
  const open = await keepRunRecordOpen(files);
  removal.release();
  scope.receive({ kind: PageMessageKind.Stop });
  await waitForEventLoopTurn();
  open.close();
  assert.deepEqual([scope.unread(), scope.closed], [[ENDED], true]);
});

test("a stop while the package is written aborts it, which leaves the file as it was and free, and then the worker ends", async (context) => {
  const { folder, file } = await storedPackage(context);
  let written: () => void = () => undefined;
  const writing = new Promise<void>((resolve) => {
    written = resolve;
  });
  const scope = await saveOnFile(context, { kind: FileChoice.Chosen, file }, async (page) => {
    await page.writePackage(new Uint8Array([1]));
    written();
    await new Promise(() => undefined);
  });
  await writing;
  scope.receive({ kind: PageMessageKind.Stop });
  await fileUnlocked(file);
  await waitForEventLoopTurn();
  assert.equal(scope.closed, true);
  assert.deepEqual(await readStoredFile(folder, "package.zip"), STORED);
});

test("a stop makes a stored file ask of the run after it fail at once, without reaching the worker holding the stored files, and the worker tells the page that it ended as its last message, also when the run fails after", async (context) => {
  const { port1: held, port2: asking } = storedFilesChannel(context);
  const reached: unknown[] = [];
  const answering: StoredFilePort = {
    onmessage: null,
    postMessage: (message) => {
      held.postMessage(message);
    },
  };
  held.onmessage = (event: MessageEvent<unknown>) => {
    reached.push(event.data);
    answering.onmessage?.(event);
  };
  answerStoredFilesOn(answering, new InstallStore());
  let running: () => void = () => undefined;
  const runs = new Promise<void>((resolve) => {
    running = resolve;
  });
  let askAfterStop: () => void = () => undefined;
  const stopped = new Promise<void>((resolve) => {
    askAfterStop = resolve;
  });
  const failures: unknown[] = [];
  const scope = await installWorker(context, new UsbSystemDouble([]), {
    install: async (page) => {
      running();
      await stopped;
      await page.createFile("boot.img", 1).catch((cause: unknown) => {
        failures.push(cause);
        throw cause;
      });
    },
  });
  scope.receive({ ...install(context), storedFiles: asking });
  await runs;
  // Listening ports keep the event loop running, so a wait that nothing can end would never fail.
  for (const port of [held, asking]) threadPort(port).unref();
  scope.receive({ kind: PageMessageKind.Stop });
  assert.deepEqual([await scope.nextPosted(), scope.unread(), scope.closed], [ENDED, [], true]);
  askAfterStop();
  await waitForEventLoopTurn();
  assert.deepEqual(
    [failures.map((failure) => failure instanceof StoredFileClientClosedError), reached, scope.unread()],
    [[true], [], []],
  );
});
