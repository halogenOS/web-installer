// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { browserUsb, type UsbScope } from "../device/usb.ts";
import { createPackageFile, storedPackageName } from "../store/install_store.ts";
import { FileChoice, type PackageFile } from "../store/package_file.ts";
import { holdStoredFileHandles } from "../store/stored_file_locks.ts";
import { StoredFileClient } from "../store/stored_file_client.ts";
import type { install, InstallFailure, pauseBeforeRetry, savePackage, sideloadPackage } from "../wasm/contract.ts";
import { isInstallFailure, pageStopped } from "./install_failure.ts";
import type { InitEngine } from "./load_once.ts";
import {
  PageMessageKind,
  UnreadableMessageError,
  WorkerMessageKind,
  readPageMessage,
  type WorkerMessage,
} from "./messages.ts";
import { PhoneAsks } from "./phone_asks.ts";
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
  pauseBeforeRetry: typeof pauseBeforeRetry;
}

export interface EngineWorkerScope extends UsbScope {
  onmessage: ((event: MessageEvent<unknown>) => void) | null;
  postMessage(message: WorkerMessage): void;
  close(): void;
}

function failureOf(cause: unknown): InstallFailure {
  return isInstallFailure(cause) ? cause : pageStopped(String(cause));
}

export function runEngineWorker(scope: EngineWorkerScope, engine: EngineWorkerExports): void {
  const filesPicked = new Waits<File[]>();

  function post(message: WorkerMessage): void {
    scope.postMessage(message);
  }

  const phoneAsks = new PhoneAsks(post);

  let endOnStop: (() => Promise<void>) | undefined;

  async function runWay(
    compiled: WebAssembly.Module,
    cpuPorts: MessagePort[],
    storedFiles: MessagePort,
    start: (ports: StoragePorts, signal: AbortSignal) => Promise<void>,
  ): Promise<void> {
    const run = new AbortController();
    try {
      await engine.init(compiled);
      await start(
        {
          filesPicked: () => filesPicked.next(run.signal),
          pauseBeforeRetry: engine.pauseBeforeRetry,
          post,
          cpuPorts,
          storedFiles: new StoredFileClient(storedFiles),
        },
        run.signal,
      );
    } catch (cause) {
      post({ kind: WorkerMessageKind.Failed, failure: failureOf(cause) });
    } finally {
      endOnStop = undefined;
      run.abort();
    }
  }

  async function install(ports: StoragePorts, signal: AbortSignal, releaseTag: string): Promise<void> {
    const page = new WorkerInstallPage({
      ...ports,
      usbSystem: browserUsb(scope),
      phoneChosen: (choiceGivenUp) => phoneAsks.takeChosenPhone(AbortSignal.any([signal, choiceGivenUp])),
    });
    await engine.install(page, releaseTag);
  }

  async function savePackage(ports: StoragePorts, target: PackageFile, releaseTag: string): Promise<void> {
    const release = await holdStoredFileHandles();
    try {
      const file = target.kind === FileChoice.Stored ? await createPackageFile(target.name) : target.file;
      const openPackage = await file.createWritable();
      endOnStop = () => openPackage.abort();
      try {
        await engine.savePackage(new WorkerPackagePage(ports, openPackage, await storedPackageName(file)), releaseTag);
      } catch (cause) {
        await openPackage.abort();
        throw cause;
      }
    } finally {
      release();
    }
  }

  async function sideload(ports: StoragePorts, signal: AbortSignal, releaseTag: string): Promise<void> {
    const page = new WorkerSideloadPage({
      ...ports,
      usbSystem: browserUsb(scope),
      phoneChosen: () => phoneAsks.takeChosenPhone(signal),
    });
    endOnStop = () => page.closePhone();
    try {
      await engine.sideloadPackage(page, releaseTag);
    } finally {
      await page.closePhone();
    }
  }

  async function endOnceTheRunIsReleased(): Promise<void> {
    await endOnStop?.();
    scope.close();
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
          sideload(ports, signal, releaseTag),
        );
        break;
      }
      case PageMessageKind.PhoneChosen:
        phoneAsks.receiveChosenPhone(message.phone, message.ask);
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
