// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { browserUsb, type PhoneId, type UsbScope } from "../device/usb.ts";
import { storedPackageName } from "../store/install_store.ts";
import { endWorkerOnceItsFilesAreClosed } from "../store/worker_file_handles.ts";
import type init from "../wasm/web_installer_wasm.js";
import type { install, pauseBeforeRetry, savePackage } from "../wasm/web_installer_wasm.js";
import type { InstallFailure } from "../wasm/contract.ts";
import { isInstallFailure, pageStopped } from "./install_failure.ts";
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
  init: typeof init;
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

  async function runInstall(phone: PhoneId, releaseTag: string, cpuPorts: MessagePort[]): Promise<void> {
    const run = new AbortController();
    try {
      await engine.init();
      const page = new WorkerInstallPage({
        findUsb: () => browserUsb(scope),
        phone,
        phoneChosenAgain: (choiceGivenUp) => phonesChosenAgain.next(choiceGivenUp),
        filesPicked: () => filesPicked.next(run.signal),
        pauseBeforeRetry: engine.pauseBeforeRetry,
        post,
        cpuPorts,
      });
      await engine.install(page, releaseTag);
    } catch (cause) {
      post({ kind: WorkerMessageKind.Failed, failure: failureOf(cause) });
    } finally {
      run.abort();
    }
  }

  async function runSavePackage(
    file: FileSystemFileHandle,
    releaseTag: string,
    cpuPorts: MessagePort[],
  ): Promise<void> {
    let page: WorkerPackagePage | undefined;
    const run = new AbortController();
    try {
      await engine.init();
      page = new WorkerPackagePage(
        { filesPicked: () => filesPicked.next(run.signal), pauseBeforeRetry: engine.pauseBeforeRetry, post, cpuPorts },
        await file.createWritable(),
        await storedPackageName(file),
      );
      await engine.savePackage(page, releaseTag);
    } catch (cause) {
      post({ kind: WorkerMessageKind.Failed, failure: failureOf(cause) });
      await page?.abortPackage();
    } finally {
      run.abort();
    }
  }

  scope.onmessage = (event: MessageEvent<unknown>) => {
    const message = readPageMessage(event.data);
    if (message === undefined) {
      throw new UnreadableMessageError("The page sent a message that the engine worker cannot read.");
    }
    switch (message.kind) {
      case PageMessageKind.Install:
        void runInstall(message.phone, message.releaseTag, message.cpuPorts);
        break;
      case PageMessageKind.SavePackage:
        void runSavePackage(message.file, message.releaseTag, message.cpuPorts);
        break;
      case PageMessageKind.PhoneChosen:
        phonesChosenAgain.deliver(message.phone);
        break;
      case PageMessageKind.FilesPicked:
        filesPicked.deliver(message.files);
        break;
      case PageMessageKind.Stop:
        endWorkerOnceItsFilesAreClosed(scope);
        break;
    }
  };
}
