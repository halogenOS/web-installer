// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { parentPort } from "node:worker_threads";
import { runCpuWorker, type CpuWorkerScope } from "../engine/cpu_worker.ts";
import { isRecord } from "../engine/posted_record.ts";
import type { CpuJob } from "../wasm/contract.ts";
import { CpuJobKind, JobOutcomeKind, Stage } from "../wasm/contract_constants.ts";
import { CpuEngineDouble } from "./cpu_worker_double.ts";

export interface StoredFileCopy {
  from: string;
  to: string;
  length: number;
}

export function readStoredFileCopy(job: CpuJob): StoredFileCopy | undefined {
  const copy: unknown = CpuJobKind.BuildImage in job ? job[CpuJobKind.BuildImage] : undefined;
  if (!isRecord(copy)) return undefined;
  const { from, to, length } = copy;
  return typeof from === "string" && typeof to === "string" && typeof length === "number"
    ? { from, to, length }
    : undefined;
}

const engine = new CpuEngineDouble();
engine.job = (page, job) => {
  const copy = readStoredFileCopy(job);
  if (copy === undefined) return Promise.reject(new Error("The job is no copy of a stored file."));
  const bytes = new Uint8Array(page.file(copy.from).read(0, copy.length)).reverse();
  const sink = page.fileFrom(copy.to, 0);
  sink.write(bytes);
  sink.flush();
  page.report({ stage: Stage.Building, partition: copy.to, done: copy.length, total: copy.length });
  return Promise.resolve({ kind: JobOutcomeKind.Done, reply: bytes.join(" ") });
};

const scope: CpuWorkerScope = {
  onmessage: null,
  close: () => {
    parentPort?.close();
  },
};
runCpuWorker(scope, engine);
parentPort?.on("message", (data: unknown) => {
  scope.onmessage?.(new MessageEvent("message", { data }));
});
