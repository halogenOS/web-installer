// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import {
  StoredFileWorkOutcomeKind,
  StoredFileWorkerCrashError,
  askStoredFileWorkerAlone,
  type KeptStoredFiles,
} from "../engine/install_session.ts";
import { reportOf, type ReportedError } from "../engine/reported_error.ts";
import { listFilesOutsideInstallFolder, removeEntriesOutsideInstallFolder } from "./install_store.ts";
import { StoredFileCallError } from "./stored_file_failure.ts";
import type { StoredFilesUnavailable } from "./stored_files_unavailable.ts";

export const KeptSizeKind = {
  Kept: "kept",
  None: "none",
  Unknown: "unknown",
  Unavailable: "unavailable",
} as const;

export type ListedSize =
  | { kind: typeof KeptSizeKind.Kept; size: number }
  | { kind: typeof KeptSizeKind.None }
  | { kind: typeof KeptSizeKind.Unknown; error: ReportedError };

export type KeptSize = ListedSize | { kind: typeof KeptSizeKind.Unavailable; reason: StoredFilesUnavailable };

export const DeletionEnd = {
  Deleted: "deleted",
  Failed: "failed",
  Unavailable: "unavailable",
} as const;

export type KeptDeletion =
  | { kind: typeof DeletionEnd.Deleted }
  | { kind: typeof DeletionEnd.Failed; error: ReportedError; left: ListedSize }
  | { kind: typeof DeletionEnd.Unavailable; reason: StoredFilesUnavailable };

function isStoreFailure(cause: unknown): cause is Error {
  return (
    cause instanceof DOMException || cause instanceof StoredFileCallError || cause instanceof StoredFileWorkerCrashError
  );
}

async function sizeKeptBy(files: KeptStoredFiles): Promise<ListedSize> {
  try {
    const kept = [...(await files.list()), ...(await listFilesOutsideInstallFolder())];
    if (kept.length === 0) return { kind: KeptSizeKind.None };
    return { kind: KeptSizeKind.Kept, size: kept.reduce((sum, { size }) => sum + size, 0) };
  } catch (cause) {
    if (!isStoreFailure(cause)) throw cause;
    return { kind: KeptSizeKind.Unknown, error: reportOf(cause) };
  }
}

export async function readKeptSize(): Promise<KeptSize> {
  const outcome = await askStoredFileWorkerAlone(sizeKeptBy);
  return outcome.kind === StoredFileWorkOutcomeKind.Answered
    ? outcome.value
    : { kind: KeptSizeKind.Unavailable, reason: outcome.reason };
}

async function deleteKeptBy(files: KeptStoredFiles, listed: (before: ListedSize) => void): Promise<KeptDeletion> {
  listed(await sizeKeptBy(files));
  const removals = await Promise.allSettled([files.removeAll(), removeEntriesOutsideInstallFolder()]);
  const failures: Error[] = [];
  for (const removal of removals) {
    if (removal.status === "fulfilled") continue;
    const cause: unknown = removal.reason;
    if (!isStoreFailure(cause)) throw cause;
    failures.push(cause);
  }
  const [failure] = failures;
  if (failure === undefined) return { kind: DeletionEnd.Deleted };
  return { kind: DeletionEnd.Failed, error: reportOf(failure), left: await sizeKeptBy(files) };
}

export async function deleteKeptDownloads(listed: (before: ListedSize) => void): Promise<KeptDeletion> {
  const outcome = await askStoredFileWorkerAlone((files) => deleteKeptBy(files, listed));
  return outcome.kind === StoredFileWorkOutcomeKind.Answered
    ? outcome.value
    : { kind: DeletionEnd.Unavailable, reason: outcome.reason };
}
