// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { TestContext } from "node:test";
import type { StoredFileLock } from "../store/stored_file_locks.ts";
import { provideGlobal } from "./globals.ts";
import { BrowserWebIdlError } from "./web_idl_error.ts";

// The names of the errors, among those that request() rejects with before a grant, that the doubles stand for:
// https://w3c.github.io/web-locks/#dom-lockmanager-request (checked 2026-11-30).
export const WebLocksError = {
  InvalidState: BrowserWebIdlError.InvalidState,
  Security: BrowserWebIdlError.Security,
} as const;
export type WebLocksError = (typeof WebLocksError)[keyof typeof WebLocksError];

const MESSAGE_OF: Record<WebLocksError, string> = {
  [WebLocksError.InvalidState]: "The document is not fully active.",
  [WebLocksError.Security]: "The request was denied.",
};

export function lockRefusal(name: WebLocksError): DOMException {
  return new DOMException(MESSAGE_OF[name], name);
}

type LockRejectionAlone = Exclude<WebLocksError, typeof WebLocksError.Security>;

function provideRejectingLocks(context: TestContext, name: WebLocksError): void {
  const locks: LockManager = {
    request: () => Promise.reject(lockRefusal(name)),
    query: () => Promise.reject(lockRefusal(name)),
  };
  provideGlobal(context, navigator, "locks", locks);
}

export function provideLocksRejectingWith(context: TestContext, name: LockRejectionAlone): void {
  provideRejectingLocks(context, name);
}

export function provideLocksOfBlockedSiteData(context: TestContext): void {
  provideRejectingLocks(context, WebLocksError.Security);
}

export function lockIsFree(lock: StoredFileLock): Promise<boolean> {
  return navigator.locks.request(lock, { ifAvailable: true }, (granted) => granted !== null);
}

export async function pendingLocks(): Promise<LockInfo[] | undefined> {
  return (await navigator.locks.query()).pending;
}
