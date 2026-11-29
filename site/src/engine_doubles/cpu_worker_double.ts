// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { TestContext } from "node:test";
import { WorkerScopeDouble } from "../browser_doubles/web_workers.ts";
import { runCpuWorker, type CpuEngineExports, type CpuWorkerStart } from "../engine/cpu_worker.ts";
import type { CpuJob, CpuJobOutcome, CpuPage } from "../wasm/contract.ts";
import type { ChunkOperationKind } from "../wasm/contract_constants.ts";
import { COMPILED_ENGINE } from "./compiled_engine.ts";

export class CpuEngineDouble implements CpuEngineExports {
  readonly loadedEngines: WebAssembly.Module[] = [];
  readonly compressedKinds: ChunkOperationKind[] = [];
  failure: Error | string | undefined;
  held = 0;
  room: number | undefined;
  job: (page: CpuPage, job: CpuJob) => Promise<CpuJobOutcome> = () => Promise.reject(new Error("The test does not run a job."));

  init = (engine: WebAssembly.Module): Promise<void> => {
    this.loadedEngines.push(engine);
    return Promise.resolve();
  };

  compressChunk = (kind: ChunkOperationKind, chunk: Uint8Array | number[]): Uint8Array<ArrayBuffer> => {
    if (this.loadedEngines.length === 0) throw new Error("The engine was called before it was loaded.");
    if (this.failure !== undefined) throw this.failure;
    this.compressedKinds.push(kind);
    return new Uint8Array(chunk).reverse();
  };

  runCpuJob = (page: CpuPage, job: CpuJob): Promise<CpuJobOutcome> => {
    if (this.loadedEngines.length === 0) throw new Error("The engine was called before it was loaded.");
    return this.job(page, job);
  };

  heldMemory = (): number => this.held;

  growMemoryTo = (bytes: number): boolean => {
    if (this.room !== undefined && bytes > this.room) return false;
    this.held = Math.max(this.held, bytes);
    return true;
  };
}

export function cpuWorkerPort(
  context: TestContext,
  engine: CpuEngineDouble,
  scope = new WorkerScopeDouble<never>(),
): MessagePort {
  const tasks = new MessageChannel();
  const storedFiles = new MessageChannel();
  context.after(() => {
    for (const port of [tasks.port1, tasks.port2, storedFiles.port1, storedFiles.port2]) port.close();
  });
  runCpuWorker(scope, engine);
  const start: CpuWorkerStart = { tasks: tasks.port1, storedFiles: storedFiles.port1, engine: COMPILED_ENGINE };
  scope.receive(start);
  return tasks.port2;
}
