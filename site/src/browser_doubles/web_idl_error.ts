// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { createDomExceptionCheck } from "../browser_errors/dom_exception_check.ts";

// The names of the DOMException errors defined by WebIDL that the browser of a test rejects with:
// https://webidl.spec.whatwg.org/#idl-DOMException-error-names (checked 2026-11-30).
export const BrowserWebIdlError = {
  Abort: "AbortError",
  Security: "SecurityError",
  NotFound: "NotFoundError",
  TypeMismatch: "TypeMismatchError",
  InvalidModification: "InvalidModificationError",
  NoModificationAllowed: "NoModificationAllowedError",
  InvalidState: "InvalidStateError",
  QuotaExceeded: "QuotaExceededError",
} as const;
export type BrowserWebIdlError = (typeof BrowserWebIdlError)[keyof typeof BrowserWebIdlError];

export const isBrowserWebIdlError = createDomExceptionCheck(BrowserWebIdlError);
