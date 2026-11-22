// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { ChunkOperationKind, type Progress } from "../wasm/contract.ts";
import { isProgress, isRecord } from "./messages.ts";

export const CpuTaskKind = {
  Compress: "compress",
  Job: "job",
} as const;

export type CpuTask =
  | { kind: typeof CpuTaskKind.Compress; operation: ChunkOperationKind; bytes: Uint8Array }
  | { kind: typeof CpuTaskKind.Job; job: object };

const OPERATIONS: readonly unknown[] = Object.values(ChunkOperationKind);

function isChunkOperationKind(value: unknown): value is ChunkOperationKind {
  return OPERATIONS.includes(value);
}

export function readCpuTask(data: unknown): CpuTask | undefined {
  if (!isRecord(data)) return undefined;
  const { kind, operation, bytes, job } = data;
  if (kind === CpuTaskKind.Compress && isChunkOperationKind(operation) && bytes instanceof Uint8Array) {
    return { kind, operation, bytes };
  }
  if (kind === CpuTaskKind.Job && isRecord(job)) return { kind, job };
  return undefined;
}

export const CpuReplyKind = {
  Compressed: "compressed",
  JobDone: "job_done",
  JobRefused: "job_refused",
  Failed: "failed",
  Report: "report",
} as const;

export type CpuReply =
  | { kind: typeof CpuReplyKind.Compressed; bytes: Uint8Array }
  | { kind: typeof CpuReplyKind.JobDone; reply: object }
  | { kind: typeof CpuReplyKind.JobRefused; failure: object }
  | { kind: typeof CpuReplyKind.Failed; name: string; message: string }
  | { kind: typeof CpuReplyKind.Report; progress: Progress };

export function readCpuReply(data: unknown): CpuReply | undefined {
  if (!isRecord(data)) return undefined;
  const { kind, bytes, reply, failure, name, message, progress } = data;
  switch (kind) {
    case CpuReplyKind.Compressed:
      return bytes instanceof Uint8Array ? { kind, bytes } : undefined;
    case CpuReplyKind.JobDone:
      return isRecord(reply) ? { kind, reply } : undefined;
    case CpuReplyKind.JobRefused:
      return isRecord(failure) ? { kind, failure } : undefined;
    case CpuReplyKind.Failed:
      return typeof name === "string" && typeof message === "string" ? { kind, name, message } : undefined;
    case CpuReplyKind.Report:
      return isProgress(progress) ? { kind, progress } : undefined;
    default:
      return undefined;
  }
}

export type TaskEnd = Exclude<CpuReply, { kind: typeof CpuReplyKind.Report }>;
