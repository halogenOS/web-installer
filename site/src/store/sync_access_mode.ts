// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
export const SyncAccessMode = {
  ReadWrite: "readwrite",
  ReadWriteUnsafe: "readwrite-unsafe",
} as const;
export type SyncAccessMode = (typeof SyncAccessMode)[keyof typeof SyncAccessMode];
