// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { BrowserWebIdlError } from "./web_idl_error.ts";

// The names of the errors that showSaveFilePicker() rejects with: AbortError where the person dismisses the dialog, and
// SecurityError where the page may not show a file picker,
// https://wicg.github.io/file-system-access/#api-showsavefilepicker (checked 2026-11-30).
export const SaveFilePickerError = {
  Abort: BrowserWebIdlError.Abort,
  Security: BrowserWebIdlError.Security,
} as const;
