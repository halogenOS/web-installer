// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { createDomExceptionCheck } from "../browser_errors/dom_exception_check.ts";
import { WebIdlError } from "../browser_errors/web_idl_error.ts";

// The names of the errors that the File System standard rejects with: https://fs.spec.whatwg.org/ (checked 2026-11-29).
export const FileSystemRefusal = {
  NotFound: WebIdlError.NotFound,
  TypeMismatch: WebIdlError.TypeMismatch,
  InvalidModification: WebIdlError.InvalidModification,
  NoModificationAllowed: WebIdlError.NoModificationAllowed,
  InvalidState: WebIdlError.InvalidState,
  QuotaExceeded: WebIdlError.QuotaExceeded,
  Security: WebIdlError.Security,
} as const;
export type FileSystemRefusal = (typeof FileSystemRefusal)[keyof typeof FileSystemRefusal];

export const isFileSystemRefusal = createDomExceptionCheck(FileSystemRefusal);
