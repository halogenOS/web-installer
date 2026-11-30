// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { isRecord } from "../engine/posted_record.ts";
import type { KeptFile } from "../wasm/contract.ts";
import { readStoredFileFailure, type StoredFileFailure } from "./stored_file_failure.ts";

export const StoredFileCallKind = {
  Keep: "keep",
  List: "list",
  Create: "create",
  CreateSessionFile: "create_session_file",
  Seal: "seal",
  Remove: "remove",
} as const;
type StoredFileCallKind = (typeof StoredFileCallKind)[keyof typeof StoredFileCallKind];
type CreateKind = typeof StoredFileCallKind.Create | typeof StoredFileCallKind.CreateSessionFile;

export type StoredFileCall =
  | { kind: typeof StoredFileCallKind.Keep; names: string[] }
  | { kind: typeof StoredFileCallKind.List }
  | { kind: CreateKind; name: string; size: number }
  | { kind: typeof StoredFileCallKind.Seal; name: string }
  | { kind: typeof StoredFileCallKind.Remove; name: string };

export interface StoredFileCallMessage {
  id: number;
  call: StoredFileCall;
}

export const CallOutcomeKind = {
  Done: "done",
  Kept: "kept",
  Listed: "listed",
  Sealed: "sealed",
  Failed: "failed",
} as const;

export type CallOutcome =
  | { kind: typeof CallOutcomeKind.Done }
  | { kind: typeof CallOutcomeKind.Kept; files: KeptFile[] }
  | { kind: typeof CallOutcomeKind.Listed; files: KeptFile[] }
  | { kind: typeof CallOutcomeKind.Sealed; file: File }
  | { kind: typeof CallOutcomeKind.Failed; failure: StoredFileFailure };

export interface CallAnswerMessage {
  id: number;
  outcome: CallOutcome;
}

function readCreate(kind: CreateKind): (fields: Record<string, unknown>) => StoredFileCall | undefined {
  return ({ name, size }) =>
    typeof name === "string" && typeof size === "number" && Number.isSafeInteger(size) && size >= 0
      ? { kind, name, size }
      : undefined;
}

const READ_CALL: Record<StoredFileCallKind, (fields: Record<string, unknown>) => StoredFileCall | undefined> = {
  [StoredFileCallKind.Keep]: ({ names }) =>
    Array.isArray(names) && names.every((name) => typeof name === "string")
      ? { kind: StoredFileCallKind.Keep, names }
      : undefined,
  [StoredFileCallKind.List]: () => ({ kind: StoredFileCallKind.List }),
  [StoredFileCallKind.Create]: readCreate(StoredFileCallKind.Create),
  [StoredFileCallKind.CreateSessionFile]: readCreate(StoredFileCallKind.CreateSessionFile),
  [StoredFileCallKind.Seal]: ({ name }) =>
    typeof name === "string" ? { kind: StoredFileCallKind.Seal, name } : undefined,
  [StoredFileCallKind.Remove]: ({ name }) =>
    typeof name === "string" ? { kind: StoredFileCallKind.Remove, name } : undefined,
};

const CALL_KINDS: readonly unknown[] = Object.values(StoredFileCallKind);

function isCallKind(value: unknown): value is StoredFileCallKind {
  return CALL_KINDS.includes(value);
}

export function readStoredFileCall(data: unknown): StoredFileCallMessage | undefined {
  if (!isRecord(data)) return undefined;
  const { id, call } = data;
  if (typeof id !== "number" || !isRecord(call) || !isCallKind(call.kind)) return undefined;
  const read = READ_CALL[call.kind](call);
  return read === undefined ? undefined : { id, call: read };
}

function isKeptFile(value: unknown): value is KeptFile {
  return isRecord(value) && typeof value.name === "string" && typeof value.size === "number";
}

function readCallOutcome(value: unknown): CallOutcome | undefined {
  if (!isRecord(value)) return undefined;
  const { kind, files, file, failure } = value;
  switch (kind) {
    case CallOutcomeKind.Done:
      return { kind };
    case CallOutcomeKind.Kept:
    case CallOutcomeKind.Listed:
      return Array.isArray(files) && files.every(isKeptFile) ? { kind, files } : undefined;
    case CallOutcomeKind.Sealed:
      return file instanceof File ? { kind, file } : undefined;
    case CallOutcomeKind.Failed: {
      const read = readStoredFileFailure(failure);
      return read === undefined ? undefined : { kind, failure: read };
    }
    default:
      return undefined;
  }
}

export function readCallAnswer(data: unknown): CallAnswerMessage | undefined {
  if (!isRecord(data) || typeof data.id !== "number") return undefined;
  const outcome = readCallOutcome(data.outcome);
  return outcome === undefined ? undefined : { id: data.id, outcome };
}
