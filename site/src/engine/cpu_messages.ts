// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { ChunkOperationKind, CpuJobKind, JobOutcomeKind, NextStepKind, ReadFault } from "../wasm/contract_constants.ts";
import type { CpuFailure, CpuJob, CpuJobOutcome, Progress } from "../wasm/contract.ts";
import { isProgress } from "./messages.ts";
import { isRecord } from "./posted_record.ts";

export const CpuTaskKind = {
  Compress: "compress",
  Job: "job",
} as const;

export type CpuWork =
  | { kind: typeof CpuTaskKind.Compress; operation: ChunkOperationKind; bytes: Uint8Array }
  | { kind: typeof CpuTaskKind.Job; job: CpuJob };

export type CpuTask = CpuWork & { memoryToHold: number };

const OPERATIONS: readonly unknown[] = Object.values(ChunkOperationKind);

function isChunkOperationKind(value: unknown): value is ChunkOperationKind {
  return OPERATIONS.includes(value);
}

const JOB_KINDS: readonly unknown[] = Object.values(CpuJobKind);

function isCpuJob(value: unknown): value is CpuJob {
  if (!isRecord(value)) return false;
  const [kind, ...others] = Object.keys(value);
  return others.length === 0 && kind !== undefined && JOB_KINDS.includes(kind) && isRecord(value[kind]);
}

const NEXT_STEP_KINDS: readonly unknown[] = Object.values(NextStepKind);
const READ_FAULTS: readonly unknown[] = Object.values(ReadFault);

function isCpuFailure(value: unknown): value is CpuFailure {
  return (
    isRecord(value) &&
    typeof value.cause === "string" &&
    isRecord(value.next_step) &&
    NEXT_STEP_KINDS.includes(value.next_step.kind) &&
    READ_FAULTS.includes(value.read_fault)
  );
}

function isJobOutcome(value: unknown): value is CpuJobOutcome {
  if (!isRecord(value)) return false;
  switch (value.kind) {
    case JobOutcomeKind.Done:
      return "reply" in value;
    case JobOutcomeKind.Refused:
      return isCpuFailure(value.failure);
    default:
      return false;
  }
}

function isByteCount(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

export function readCpuTask(data: unknown): CpuTask | undefined {
  if (!isRecord(data)) return undefined;
  const { kind, operation, bytes, job, memoryToHold } = data;
  if (!isByteCount(memoryToHold)) return undefined;
  if (kind === CpuTaskKind.Compress && isChunkOperationKind(operation) && bytes instanceof Uint8Array) {
    return { kind, operation, bytes, memoryToHold };
  }
  if (kind === CpuTaskKind.Job && isCpuJob(job)) return { kind, job, memoryToHold };
  return undefined;
}

export const CpuReplyKind = {
  Compressed: "compressed",
  JobDone: "job_done",
  Failed: "failed",
  MemoryRefused: "memory_refused",
  Report: "report",
} as const;

export type CpuReply =
  | { kind: typeof CpuReplyKind.Compressed; bytes: Uint8Array }
  | { kind: typeof CpuReplyKind.JobDone; reply: CpuJobOutcome; readBytes: number; heldMemory: number }
  | { kind: typeof CpuReplyKind.Failed; name: string; message: string }
  | { kind: typeof CpuReplyKind.MemoryRefused }
  | { kind: typeof CpuReplyKind.Report; progress: Progress };

export function readCpuReply(data: unknown): CpuReply | undefined {
  if (!isRecord(data)) return undefined;
  const { kind, bytes, reply, readBytes, heldMemory, name, message, progress } = data;
  switch (kind) {
    case CpuReplyKind.Compressed:
      return bytes instanceof Uint8Array ? { kind, bytes } : undefined;
    case CpuReplyKind.JobDone:
      return isJobOutcome(reply) && isByteCount(readBytes) && isByteCount(heldMemory)
        ? { kind, reply, readBytes, heldMemory }
        : undefined;
    case CpuReplyKind.Failed:
      return typeof name === "string" && typeof message === "string" ? { kind, name, message } : undefined;
    case CpuReplyKind.MemoryRefused:
      return { kind };
    case CpuReplyKind.Report:
      return isProgress(progress) ? { kind, progress } : undefined;
    default:
      return undefined;
  }
}

export type TaskEnd = Exclude<CpuReply, { kind: typeof CpuReplyKind.Report | typeof CpuReplyKind.MemoryRefused }>;
