// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PhoneId } from "../device/usb.ts";
import type { PackageFile } from "../store/package_file.ts";
import { StoredFileClient } from "../store/stored_file_client.ts";
import { runSessionAlone, runWithoutSession } from "../store/stored_file_locks.ts";
import { StoredFileWorkerMessageKind, type StoredFileWorkerMessage } from "../store/stored_file_worker.ts";
import { StoredFilesUnavailable, unavailableReasonOf } from "../store/stored_files_unavailable.ts";
import type { KeptFile } from "../wasm/contract.ts";
import type { CpuWorkerStart } from "./cpu_worker.ts";
import {
  PageMessageKind,
  WorkerMessageKind,
  readWorkerMessage,
  type PageMessage,
  type WorkerMessage,
} from "./messages.ts";
import { thrownCauseOf } from "./reported_error.ts";
import { RunStopKind, runStopOf, type RunStop } from "./run_stop.ts";

export type MessageOfOngoingRun = Exclude<
  WorkerMessage,
  { kind: typeof WorkerMessageKind.RunStopped | typeof WorkerMessageKind.Ended }
>;

export interface InstallEvents {
  onMessage: (message: MessageOfOngoingRun) => void;
  onRunStopped: (stop: RunStop) => void;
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

function deliverToPage(events: InstallEvents, deliver: () => void): void {
  try {
    deliver();
  } catch (cause) {
    events.onRunStopped({ kind: RunStopKind.Thrown, cause: thrownCauseOf(cause) });
  }
}

function reportCrashesOf(worker: Worker, events: InstallEvents): Worker {
  worker.onerror = (event) => {
    const report = reportOfWorkerError(event, "A worker of the page failed to start.");
    events.onRunStopped({ kind: RunStopKind.WorkerFailed, report });
  };
  return worker;
}

// A product choice: the longest that the page lets a stopped engine worker close the phone and its run record before it
// terminates that worker, since the next session waits until the worker holding the stored files has let go of them.
const STOPPED_ENGINE_WORKER_GRACE_MILLISECONDS = 10_000;

// The engine worker waits for each answer of the worker holding the stored files with its thread blocked, so that
// worker may stop only once the engine worker asks nothing more: once the engine worker says that it ended, which it
// does only after the stop of the page, once its script failed to start, which the browser tells with a plain error
// event where an error thrown by the script comes as an ErrorEvent, or once the page terminated it after the grace.
class EngineWorkerEnd {
  readonly reached: Promise<void>;
  readonly #worker: Worker;
  #reach: () => void = () => undefined;

  constructor(worker: Worker) {
    this.#worker = worker;
    this.reached = new Promise((reach) => {
      this.#reach = reach;
    });
    worker.addEventListener("error", (event) => {
      if (!(event instanceof ErrorEvent)) this.#reach();
    });
  }

  watchAfterStop(): void {
    this.#worker.addEventListener("message", (event: MessageEvent<unknown>) => {
      if (readWorkerMessage(event.data)?.kind === WorkerMessageKind.Ended) this.#reach();
    });
    const terminationAfterGrace = setTimeout(() => {
      this.#worker.terminate();
      this.#reach();
    }, STOPPED_ENGINE_WORKER_GRACE_MILLISECONDS);
    void this.reached.then(() => {
      clearTimeout(terminationAfterGrace);
    });
  }
}

export class InstallSession {
  readonly #worker: Worker;
  readonly #workerEnd: EngineWorkerEnd;
  readonly #storedFileWorker: Worker;
  readonly #cpuWorkers: Worker[];
  readonly #ended = new AbortController();

  static install(releaseTag: string, engine: WebAssembly.Module, events: InstallEvents): InstallSession | RunStop {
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
  ): InstallSession | RunStop {
    return InstallSession.#start(events, engine, (inputs) => ({
      kind: PageMessageKind.SavePackage,
      target,
      releaseTag,
      ...inputs,
    }));
  }

  static sideload(releaseTag: string, engine: WebAssembly.Module, events: InstallEvents): InstallSession | RunStop {
    return InstallSession.#start(events, engine, (inputs) => ({
      kind: PageMessageKind.Sideload,
      releaseTag,
      ...inputs,
    }));
  }

  static sideloadSavedPackage(zip: File, engine: WebAssembly.Module, events: InstallEvents): InstallSession | RunStop {
    return InstallSession.#start(events, engine, (inputs) => ({
      kind: PageMessageKind.SideloadSavedPackage,
      zip,
      ...inputs,
    }));
  }

  static #start(events: InstallEvents, engine: WebAssembly.Module, start: RunStart): InstallSession | RunStop {
    if (!pageHasSharedMemory()) return { kind: RunStopKind.StoredFilesUnavailable, reason: StoredFilesUnavailable.NoSharedMemory };
    return new InstallSession(events, engine, start);
  }

  private constructor(events: InstallEvents, engine: WebAssembly.Module, start: RunStart) {
    this.#storedFileWorker = reportCrashesOf(startStoredFileWorker(), events);
    this.#worker = reportCrashesOf(
      new Worker(new URL("./engine_worker_main.ts", import.meta.url), { type: "module" }),
      events,
    );
    this.#workerEnd = new EngineWorkerEnd(this.#worker);
    this.#worker.onmessage = (event: MessageEvent<unknown>) => {
      const message = readWorkerMessage(event.data);
      if (message === undefined) {
        events.onRunStopped({
          kind: RunStopKind.WorkerFailed,
          report: "The engine worker sent a message that the page cannot read.",
        });
        return;
      }
      if (message.kind === WorkerMessageKind.Ended) {
        events.onRunStopped({
          kind: RunStopKind.WorkerFailed,
          report: "The engine worker ended before the page stopped it.",
        });
        return;
      }
      deliverToPage(events, () => {
        if (message.kind === WorkerMessageKind.RunStopped) events.onRunStopped(message.stop);
        else events.onMessage(message);
      });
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
      events.onRunStopped(runStopOf(cause));
    });
  }

  choosePhone(phone: PhoneId, ask: number): void {
    this.#post({ kind: PageMessageKind.PhoneChosen, phone, ask });
  }

  reportPhoneNotBack(): void {
    this.#post({ kind: PageMessageKind.PhoneNotBack });
  }

  pickFiles(files: File[]): void {
    this.#post({ kind: PageMessageKind.FilesPicked, files });
  }

  end(): void {
    if (this.#ended.signal.aborted) return;
    for (const worker of [this.#worker, this.#storedFileWorker, ...this.#cpuWorkers]) {
      worker.onmessage = null;
      worker.onerror = null;
    }
    this.#workerEnd.watchAfterStop();
    const stop: PageMessage = { kind: PageMessageKind.Stop };
    this.#worker.postMessage(stop);
    for (const worker of this.#cpuWorkers) worker.terminate();
    this.#ended.abort();
    void this.#workerEnd.reached.then(() => {
      const stopStoredFiles: StoredFileWorkerMessage = { kind: StoredFileWorkerMessageKind.Stop };
      this.#storedFileWorker.postMessage(stopStoredFiles);
    });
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
  | { kind: typeof StoredFileWorkOutcomeKind.Unavailable; reason: StoredFilesUnavailable };

export async function askStoredFileWorkerAlone<T>(
  ask: (files: KeptStoredFiles) => Promise<T>,
): Promise<StoredFileWorkOutcome<T>> {
  if (!pageHasSharedMemory()) {
    return { kind: StoredFileWorkOutcomeKind.Unavailable, reason: StoredFilesUnavailable.NoSharedMemory };
  }
  try {
    return { kind: StoredFileWorkOutcomeKind.Answered, value: await runWithoutSession(() => askNewStoredFileWorker(ask)) };
  } catch (cause) {
    const reason = unavailableReasonOf(cause);
    if (reason === undefined) throw cause;
    return { kind: StoredFileWorkOutcomeKind.Unavailable, reason };
  }
}
