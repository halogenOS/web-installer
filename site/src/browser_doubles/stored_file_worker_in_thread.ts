// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { TestContext } from "node:test";
import { runStoredFileWorker } from "../store/stored_file_worker.ts";
import { WorkerFileHandles } from "../store/worker_file_handles.ts";
import { WorkerDouble, WorkerRole, WorkerScopeDouble, provideWorkers, type StartedWorkers } from "./web_workers.ts";

class WorkerRunningStoredFilesInThread extends WorkerDouble {
  readonly #scope = new WorkerScopeDouble<never>();

  constructor(script: URL) {
    super(script);
    if (this.role === WorkerRole.StoredFiles) runStoredFileWorker(this.#scope, new WorkerFileHandles());
  }

  override postMessage(message: unknown): void {
    super.postMessage(message);
    if (this.role === WorkerRole.StoredFiles) queueMicrotask(() => this.#deliver(message));
  }

  #deliver(message: unknown): void {
    try {
      this.#scope.receive(message);
    } catch (thrown) {
      this.fail(thrown instanceof Error ? thrown.message : String(thrown));
    }
  }
}

export function provideWorkersRunningStoredFilesInThread(context: TestContext): StartedWorkers {
  return provideWorkers(context, WorkerRunningStoredFilesInThread);
}
