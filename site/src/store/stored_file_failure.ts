// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { isRecord } from "../engine/posted_record.ts";
import { errorOf, readReportedError, reportOf, type ReportedError } from "../engine/reported_error.ts";
import { StorageRefusedError } from "./storage_refused_error.ts";

export const StoredFileFailureKind = {
  Thrown: "thrown",
  StorageRefused: "storage_refused",
} as const;

export type StoredFileFailure =
  | { kind: typeof StoredFileFailureKind.Thrown; error: ReportedError }
  | { kind: typeof StoredFileFailureKind.StorageRefused; error: ReportedError };

export class StoredFileCallError extends Error {
  constructor({ name, message }: ReportedError) {
    super(message);
    this.name = name;
  }
}

export function storedFileFailureOf(cause: unknown): StoredFileFailure {
  return cause instanceof StorageRefusedError
    ? { kind: StoredFileFailureKind.StorageRefused, error: reportOf(cause.cause) }
    : { kind: StoredFileFailureKind.Thrown, error: reportOf(cause) };
}

export function errorOfStoredFileFailure(failure: StoredFileFailure): Error {
  switch (failure.kind) {
    case StoredFileFailureKind.Thrown:
      return new StoredFileCallError(failure.error);
    case StoredFileFailureKind.StorageRefused:
      return new StorageRefusedError(errorOf(failure.error));
  }
}

export function readStoredFileFailure(value: unknown): StoredFileFailure | undefined {
  if (!isRecord(value)) return undefined;
  const { kind, error } = value;
  if (kind !== StoredFileFailureKind.Thrown && kind !== StoredFileFailureKind.StorageRefused) return undefined;
  const reported = readReportedError(error);
  return reported === undefined ? undefined : { kind, error: reported };
}
