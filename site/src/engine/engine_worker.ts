// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { browserUsb, type UsbScope } from "../device/usb.ts";
import { createPackageFile, storedPackageName } from "../store/install_store.ts";
import { FileChoice, type PackageFile } from "../store/package_file.ts";
import { holdStoredFileHandles } from "../store/stored_file_locks.ts";
import { StoredFileClient } from "../store/stored_file_client.ts";
import { UnendedRunRecord } from "../store/unended_run_record.ts";
import { fileHandlesOfThisWorker } from "../store/worker_file_handles.ts";
import type {
  install,
  pauseBeforeRetry,
  savePackage,
  sideloadPackage,
  sideloadSavedPackage,
  SideloadPage,
} from "../wasm/contract.ts";
import type { InitEngine } from "./load_once.ts";
import {
  PageMessageKind,
  UnreadableMessageError,
  WorkerMessageKind,
  readPageMessage,
  type WorkerMessage,
} from "./messages.ts";
import { PhoneAsks } from "./phone_asks.ts";
import { runStopOf, type EngineRunStop } from "./run_stop.ts";
import { Waits } from "./waits.ts";
import { WorkerInstallPage } from "./worker_install_page.ts";
import { WorkerPackagePage } from "./worker_package_page.ts";
import { WorkerSideloadPage } from "./worker_sideload_page.ts";
import type { StoragePorts } from "./worker_storage_page.ts";

export interface EngineWorkerExports {
  init: InitEngine;
  install: typeof install;
  savePackage: typeof savePackage;
  sideloadPackage: typeof sideloadPackage;
  sideloadSavedPackage: typeof sideloadSavedPackage;
  pauseBeforeRetry: typeof pauseBeforeRetry;
}

export interface EngineWorkerScope extends UsbScope {
  onmessage: ((event: MessageEvent<unknown>) => void) | null;
  postMessage(message: WorkerMessage): void;
  close(): void;
}

export function runEngineWorker(scope: EngineWorkerScope, engine: EngineWorkerExports): void {
  const filesPicked = new Waits<File[]>();
  let endedToPage = false;

  function post(message: WorkerMessage): void {
    if (!endedToPage) scope.postMessage(message);
  }

  const phoneAsks = new PhoneAsks(post);
  const phoneNotBackReports = new Waits<void>();

  let endOnStop: (() => Promise<void>) | undefined;
  let storedFiles: StoredFileClient | undefined;
  let runRecord: Promise<UnendedRunRecord> | undefined;
  let runRecordEnded: Promise<EngineRunStop | undefined> = Promise.resolve(undefined);

  function openRunRecord(): Promise<UnendedRunRecord> {
    runRecord = UnendedRunRecord.open(fileHandlesOfThisWorker);
    return runRecord;
  }

  // A stop that comes while the run opens or removes its record waits for the removal, since closing the worker drops
  // it. A record that failed to open stops the run, which reports that failure itself.
  function endRunRecord(): Promise<EngineRunStop | undefined> {
    const record = runRecord;
    runRecord = undefined;
    if (record !== undefined) {
      runRecordEnded = record.then(
        (opened) => opened.end().then(() => undefined, runStopOf),
        () => undefined,
      );
    }
    return runRecordEnded;
  }

  async function runOnce(
    compiled: WebAssembly.Module,
    cpuPorts: MessagePort[],
    files: StoredFileClient,
    start: (ports: StoragePorts, signal: AbortSignal) => Promise<void>,
    signal: AbortSignal,
  ): Promise<void> {
    await engine.init(compiled);
    const readerRecord = await openRunRecord();
    await start(
      {
        filesPicked: () => filesPicked.next(signal),
        pauseBeforeRetry: engine.pauseBeforeRetry,
        post,
        cpuPorts,
        readerRecord,
        storedFiles: files,
      },
      signal,
    );
  }

  async function runWay(
    compiled: WebAssembly.Module,
    cpuPorts: MessagePort[],
    storedFilesPort: MessagePort,
    start: (ports: StoragePorts, signal: AbortSignal) => Promise<void>,
  ): Promise<void> {
    const run = new AbortController();
    const files = new StoredFileClient(storedFilesPort);
    storedFiles = files;
    const runStop = await runOnce(compiled, cpuPorts, files, start, run.signal).then(() => undefined, runStopOf);
    if (runStop !== undefined) post({ kind: WorkerMessageKind.RunStopped, stop: runStop });
    endOnStop = undefined;
    const recordStop = await endRunRecord();
    run.abort();
    if (runStop === undefined && recordStop !== undefined) post({ kind: WorkerMessageKind.RunStopped, stop: recordStop });
  }

  async function install(ports: StoragePorts, signal: AbortSignal, releaseTag: string): Promise<void> {
    const page = new WorkerInstallPage({
      ...ports,
      usbSystem: browserUsb(scope),
      phoneChosen: (choiceGivenUp) => phoneAsks.takeChosenPhone(AbortSignal.any([signal, choiceGivenUp])),
      phoneNotBack: (waitGivenUp) => phoneNotBackReports.next(AbortSignal.any([signal, waitGivenUp])),
    });
    await engine.install(page, releaseTag);
  }

  async function savePackage(ports: StoragePorts, target: PackageFile, releaseTag: string): Promise<void> {
    const release = await holdStoredFileHandles();
    try {
      const file = target.kind === FileChoice.Stored ? await createPackageFile(target.name) : target.file;
      const openPackage = await file.createWritable();
      endOnStop = () => openPackage.abort();
      const zipToHandOver = target.kind === FileChoice.Stored ? file : undefined;
      try {
        const page = new WorkerPackagePage(ports, openPackage, await storedPackageName(file), zipToHandOver);
        await engine.savePackage(page, releaseTag);
      } catch (cause) {
        await openPackage.abort();
        throw cause;
      }
    } finally {
      release();
    }
  }

  async function sideload(
    ports: StoragePorts,
    signal: AbortSignal,
    send: (page: SideloadPage) => Promise<void>,
  ): Promise<void> {
    const page = new WorkerSideloadPage({
      ...ports,
      usbSystem: browserUsb(scope),
      phoneChosen: () => phoneAsks.takeChosenPhone(signal),
    });
    endOnStop = () => page.closePhone();
    try {
      await send(page);
    } finally {
      await page.closePhone();
    }
  }

  // The run goes on until the worker closes, and the worker holding the stored files answers it until the page learns
  // that this worker ended. So the client fails every later ask before the page learns it, or an ask would wait for an
  // ended worker with this thread blocked, and this worker would never close and let go of its locks.
  async function endOnceTheRunIsReleased(): Promise<void> {
    try {
      await Promise.all([endOnStop?.(), endRunRecord()]);
    } finally {
      storedFiles?.close();
      post({ kind: WorkerMessageKind.Ended });
      endedToPage = true;
      scope.close();
    }
  }

  scope.onmessage = (event: MessageEvent<unknown>) => {
    const message = readPageMessage(event.data);
    if (message === undefined) {
      throw new UnreadableMessageError("The page sent a message that the engine worker cannot read.");
    }
    switch (message.kind) {
      case PageMessageKind.Install: {
        const { releaseTag } = message;
        void runWay(message.engine, message.cpuPorts, message.storedFiles, (ports, signal) =>
          install(ports, signal, releaseTag),
        );
        break;
      }
      case PageMessageKind.SavePackage: {
        const { target, releaseTag } = message;
        void runWay(message.engine, message.cpuPorts, message.storedFiles, (ports) =>
          savePackage(ports, target, releaseTag),
        );
        break;
      }
      case PageMessageKind.Sideload: {
        const { releaseTag } = message;
        void runWay(message.engine, message.cpuPorts, message.storedFiles, (ports, signal) =>
          sideload(ports, signal, (page) => engine.sideloadPackage(page, releaseTag)),
        );
        break;
      }
      case PageMessageKind.SideloadSavedPackage: {
        const { zip } = message;
        void runWay(message.engine, message.cpuPorts, message.storedFiles, (ports, signal) =>
          sideload(ports, signal, (page) => engine.sideloadSavedPackage(page, zip)),
        );
        break;
      }
      case PageMessageKind.PhoneChosen:
        phoneAsks.receiveChosenPhone(message.phone, message.ask);
        break;
      case PageMessageKind.PhoneNotBack:
        phoneNotBackReports.deliverToRunningWaits();
        break;
      case PageMessageKind.FilesPicked:
        filesPicked.deliver(message.files);
        break;
      case PageMessageKind.Stop:
        void endOnceTheRunIsReleased();
        break;
    }
  };
}
