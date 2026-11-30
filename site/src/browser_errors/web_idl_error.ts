// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { StorageFullName } from "../wasm/contract_constants.ts";
import { createDomExceptionCheck } from "./dom_exception_check.ts";

// The names of the DOMException errors defined by WebIDL that the page throws or checks:
// https://webidl.spec.whatwg.org/#idl-DOMException-error-names (checked 2026-11-30).
export const WebIdlError = {
  Abort: "AbortError",
  NotAllowed: "NotAllowedError",
  NotReadable: "NotReadableError",
  NotFound: "NotFoundError",
  TypeMismatch: "TypeMismatchError",
  InvalidModification: "InvalidModificationError",
  NoModificationAllowed: "NoModificationAllowedError",
  InvalidState: "InvalidStateError",
  QuotaExceeded: StorageFullName.QuotaExceededError,
  Security: "SecurityError",
} as const;
export type WebIdlError = (typeof WebIdlError)[keyof typeof WebIdlError];

export const isWebIdlError = createDomExceptionCheck(WebIdlError);
