// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PhoneId } from "../device/usb.ts";
import type { PackageFile } from "../store/package_file.ts";
import { StoredFileClient } from "../store/stored_file_client.ts";
import { runSessionAlone, runWithoutSession } from "../store/stored_file_locks.ts";
import { StoredFileWorkerMessageKind, type StoredFileWorkerMessage } from "../store/stored_file_worker.ts";
import type { InstallFailure, KeptFile } from "../wasm/contract.ts";
import type { CpuWorkerStart } from "./cpu_worker.ts";
import { sharedMemoryUnavailable } from "./install_failure.ts";
import {
  PageMessageKind,
  readWorkerMessage,
  type PageMessage,
  type WorkerMessage,
} from "./messages.ts";

export interface InstallEvents {
  onMessage: (message: WorkerMessage) => void;
  onCrash: (report: string) => void;
}

interface RunInputs {
  engine: WebAssembly.Module;
  cpuPorts: MessagePort[];
  storedFiles: MessagePort;
}

type RunStart = (inputs: RunInputs) => PageMessage;

interface CpuChannels {
  tasks: MessageChannel;
  storedFiles: MessageChannel;
}

function pageHasSharedMemory(): boolean {
  return globalThis.crossOriginIsolated === true;
}

function startStoredFileWorker(): Worker {
  return new Worker(new URL("../store/stored_file_worker_main.ts", import.meta.url), { type: "module" });
}

function reportOfWorkerError(event: Event, notStarted: string): string {
  return event instanceof ErrorEvent && event.message !== "" ? event.message : notStarted;
}

function reportCrashesOf(worker: Worker, events: InstallEvents): Worker {
  worker.onerror = (event) => {
    events.onCrash(reportOfWorkerError(event, "A worker of the page failed to start."));
  };
  return worker;
}

export class InstallSession {
  readonly #worker: Worker;
  readonly #storedFileWorker: Worker;
  readonly #cpuWorkers: Worker[];
  readonly #ended = new AbortController();

  static install(releaseTag: string, engine: WebAssembly.Module, events: InstallEvents): InstallSession | InstallFailure {
    return InstallSession.#start(events, engine, (inputs) => ({
      kind: PageMessageKind.Install,
      releaseTag,
      ...inputs,
    }));
  }

  static savePackage(
    target: PackageFile,
    releaseTag: string,
    engine: WebAssembly.Module,
    events: InstallEvents,
  ): InstallSession | InstallFailure {
    return InstallSession.#start(events, engine, (inputs) => ({
      kind: PageMessageKind.SavePackage,
      target,
      releaseTag,
      ...inputs,
    }));
  }

  static sideload(releaseTag: string, engine: WebAssembly.Module, events: InstallEvents): InstallSession | InstallFailure {
    return InstallSession.#start(events, engine, (inputs) => ({
      kind: PageMessageKind.Sideload,
      releaseTag,
      ...inputs,
    }));
  }

  static #start(events: InstallEvents, engine: WebAssembly.Module, start: RunStart): InstallSession | InstallFailure {
    if (!pageHasSharedMemory()) return sharedMemoryUnavailable();
    return new InstallSession(events, engine, start);
  }

  private constructor(events: InstallEvents, engine: WebAssembly.Module, start: RunStart) {
    this.#storedFileWorker = reportCrashesOf(startStoredFileWorker(), events);
    this.#worker = reportCrashesOf(
      new Worker(new URL("./engine_worker_main.ts", import.meta.url), { type: "module" }),
      events,
    );
    this.#worker.onmessage = (event: MessageEvent<unknown>) => {
      const message = readWorkerMessage(event.data);
      if (message === undefined) {
        events.onCrash("The engine worker sent a message that the page cannot read.");
        return;
      }
      try {
        events.onMessage(message);
      } catch (cause) {
        events.onCrash(String(cause));
      }
    };
    const cpuChannels: CpuChannels[] = Array.from({ length: navigator.hardwareConcurrency }, () => ({
      tasks: new MessageChannel(),
      storedFiles: new MessageChannel(),
    }));
    this.#cpuWorkers = cpuChannels.map(({ tasks, storedFiles }) => {
      const worker = reportCrashesOf(
        new Worker(new URL("./cpu_worker_main.ts", import.meta.url), { type: "module" }),
        events,
      );
      const cpuStart: CpuWorkerStart = { tasks: tasks.port1, storedFiles: storedFiles.port1, engine };
      worker.postMessage(cpuStart, [tasks.port1, storedFiles.port1]);
      return worker;
    });
    const engineFiles = new MessageChannel();
    const served = [engineFiles.port1, ...cpuChannels.map(({ storedFiles }) => storedFiles.port2)];
    const run: RunInputs = {
      engine,
      cpuPorts: cpuChannels.map(({ tasks }) => tasks.port2),
      storedFiles: engineFiles.port2,
    };
    runSessionAlone(this.#ended.signal, () => {
      const serve: StoredFileWorkerMessage = { kind: StoredFileWorkerMessageKind.Serve, ports: served };
      this.#storedFileWorker.postMessage(serve, served);
      this.#worker.postMessage(start(run), [...run.cpuPorts, run.storedFiles]);
    }).catch((cause: unknown) => {
      events.onCrash(String(cause));
    });
  }

  choosePhone(phone: PhoneId, ask: number): void {
    this.#post({ kind: PageMessageKind.PhoneChosen, phone, ask });
  }

  pickFiles(files: File[]): void {
    this.#post({ kind: PageMessageKind.FilesPicked, files });
  }

  end(): void {
    for (const worker of [this.#worker, this.#storedFileWorker, ...this.#cpuWorkers]) {
      worker.onmessage = null;
      worker.onerror = null;
    }
    const stopStoredFiles: StoredFileWorkerMessage = { kind: StoredFileWorkerMessageKind.Stop };
    this.#storedFileWorker.postMessage(stopStoredFiles);
    const stop: PageMessage = { kind: PageMessageKind.Stop };
    this.#worker.postMessage(stop);
    for (const worker of this.#cpuWorkers) worker.terminate();
    this.#ended.abort();
  }

  #post(message: PageMessage): void {
    this.#worker.postMessage(message);
  }
}

export class StoredFileWorkerCrashError extends Error {
  override name = "StoredFileWorkerCrashError";
}

export interface KeptStoredFiles {
  list(): Promise<KeptFile[]>;
  removeAll(): Promise<void>;
}

function keptFilesServedBy(client: StoredFileClient): KeptStoredFiles {
  return {
    list: () => client.list(),
    removeAll: async () => {
      await client.keep([]);
    },
  };
}

async function askNewStoredFileWorker<T>(ask: (files: KeptStoredFiles) => Promise<T>): Promise<T> {
  const worker = startStoredFileWorker();
  const channel = new MessageChannel();
  const client = new StoredFileClient(channel.port2);
  worker.onerror = (event) => {
    client.fail(
      new StoredFileWorkerCrashError(
        reportOfWorkerError(event, "The worker that holds the stored files failed to start."),
      ),
    );
  };
  const serve: StoredFileWorkerMessage = { kind: StoredFileWorkerMessageKind.Serve, ports: [channel.port1] };
  worker.postMessage(serve, [channel.port1]);
  try {
    return await ask(keptFilesServedBy(client));
  } finally {
    worker.onerror = null;
    channel.port2.close();
    const stop: StoredFileWorkerMessage = { kind: StoredFileWorkerMessageKind.Stop };
    worker.postMessage(stop);
  }
}

export const StoredFileWorkOutcomeKind = {
  Answered: "answered",
  Unavailable: "unavailable",
} as const;

export type StoredFileWorkOutcome<T> =
  | { kind: typeof StoredFileWorkOutcomeKind.Answered; value: T }
  | { kind: typeof StoredFileWorkOutcomeKind.Unavailable; failure: InstallFailure };

export async function askStoredFileWorkerAlone<T>(
  ask: (files: KeptStoredFiles) => Promise<T>,
): Promise<StoredFileWorkOutcome<T>> {
  if (!pageHasSharedMemory()) return { kind: StoredFileWorkOutcomeKind.Unavailable, failure: sharedMemoryUnavailable() };
  return { kind: StoredFileWorkOutcomeKind.Answered, value: await runWithoutSession(() => askNewStoredFileWorker(ask)) };
}
