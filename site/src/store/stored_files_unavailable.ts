// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { StorageRefusedError } from "./storage_refused_error.ts";

export const StoredFilesUnavailable = {
  NoSharedMemory: "no_shared_memory",
  StorageRefused: "storage_refused",
} as const;
export type StoredFilesUnavailable = (typeof StoredFilesUnavailable)[keyof typeof StoredFilesUnavailable];

const REASONS: readonly unknown[] = Object.values(StoredFilesUnavailable);

export function isStoredFilesUnavailable(value: unknown): value is StoredFilesUnavailable {
  return REASONS.includes(value);
}

export function unavailableReasonOf(cause: unknown): typeof StoredFilesUnavailable.StorageRefused | undefined {
  return cause instanceof StorageRefusedError ? StoredFilesUnavailable.StorageRefused : undefined;
}
