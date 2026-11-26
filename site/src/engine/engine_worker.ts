// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { browserUsb, type PhoneId, type UsbScope } from "../device/usb.ts";
import { createPackageFile, storedPackageName } from "../store/install_store.ts";
import { FileChoice, type PackageFile } from "../store/package_file.ts";
import { holdStoredFileHandles } from "../store/stored_file_locks.ts";
import { StoredFileClient } from "../store/stored_file_client.ts";
import type { install, InstallFailure, pauseBeforeRetry, savePackage } from "../wasm/contract.ts";
import { isInstallFailure, pageStopped } from "./install_failure.ts";
import type { InitEngine } from "./load_once.ts";
import {
  PageMessageKind,
  UnreadableMessageError,
  WorkerMessageKind,
  readPageMessage,
  type WorkerMessage,
} from "./messages.ts";
import { Waits } from "./waits.ts";
import { WorkerInstallPage } from "./worker_install_page.ts";
import { WorkerPackagePage } from "./worker_package_page.ts";

export interface EngineWorkerExports {
  init: InitEngine;
  install: typeof install;
  savePackage: typeof savePackage;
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
  const phonesChosenAgain = new Waits<PhoneId>();
  const filesPicked = new Waits<File[]>();

  function post(message: WorkerMessage): void {
    scope.postMessage(message);
  }

  let openPackage: FileSystemWritableFileStream | undefined;

  async function runInstall(
    phone: PhoneId,
    releaseTag: string,
    compiled: WebAssembly.Module,
    cpuPorts: MessagePort[],
    storedFiles: MessagePort,
  ): Promise<void> {
    const run = new AbortController();
    try {
      await engine.init(compiled);
      const page = new WorkerInstallPage({
        findUsb: () => browserUsb(scope),
        phone,
        phoneChosenAgain: (choiceGivenUp) => phonesChosenAgain.next(choiceGivenUp),
        filesPicked: () => filesPicked.next(run.signal),
        pauseBeforeRetry: engine.pauseBeforeRetry,
        post,
        cpuPorts,
        storedFiles: new StoredFileClient(storedFiles),
      });
      await engine.install(page, releaseTag);
    } catch (cause) {
      post({ kind: WorkerMessageKind.Failed, failure: failureOf(cause) });
    } finally {
      run.abort();
    }
  }

  async function runSavePackage(
    target: PackageFile,
    releaseTag: string,
    compiled: WebAssembly.Module,
    cpuPorts: MessagePort[],
    storedFiles: MessagePort,
  ): Promise<void> {
    const run = new AbortController();
    const release = await holdStoredFileHandles();
    try {
      await engine.init(compiled);
      const file = target.kind === FileChoice.Stored ? await createPackageFile(target.name) : target.file;
      openPackage = await file.createWritable();
      const page = new WorkerPackagePage(
        {
          filesPicked: () => filesPicked.next(run.signal),
          pauseBeforeRetry: engine.pauseBeforeRetry,
          post,
          cpuPorts,
          storedFiles: new StoredFileClient(storedFiles),
        },
        openPackage,
        await storedPackageName(file),
      );
      await engine.savePackage(page, releaseTag);
    } catch (cause) {
      post({ kind: WorkerMessageKind.Failed, failure: failureOf(cause) });
      await openPackage?.abort();
    } finally {
      openPackage = undefined;
      release();
      run.abort();
    }
  }

  async function endOnceThePackageIsAborted(): Promise<void> {
    await openPackage?.abort();
    scope.close();
  }

  scope.onmessage = (event: MessageEvent<unknown>) => {
    const message = readPageMessage(event.data);
    if (message === undefined) {
      throw new UnreadableMessageError("The page sent a message that the engine worker cannot read.");
    }
    switch (message.kind) {
      case PageMessageKind.Install:
        void runInstall(message.phone, message.releaseTag, message.engine, message.cpuPorts, message.storedFiles);
        break;
      case PageMessageKind.SavePackage:
        void runSavePackage(message.target, message.releaseTag, message.engine, message.cpuPorts, message.storedFiles);
        break;
      case PageMessageKind.PhoneChosen:
        phonesChosenAgain.deliver(message.phone);
        break;
      case PageMessageKind.FilesPicked:
        filesPicked.deliver(message.files);
        break;
      case PageMessageKind.Stop:
        void endOnceThePackageIsAborted();
        break;
    }
  };
}
