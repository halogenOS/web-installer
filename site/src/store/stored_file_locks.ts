// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { createDomExceptionCheck } from "../browser_errors/dom_exception_check.ts";
import { WebIdlError } from "../browser_errors/web_idl_error.ts";
import { StorageRefusedError } from "./storage_refused_error.ts";

export const StoredFileLock = {
  OneSessionAtATime: "install session",
  // The worker holding the stored files holds it from its first open of a stored file until it has closed them all,
  // and the engine worker while it writes the package, both in shared mode.
  StoredFileHandles: "stored file handles",
} as const;
export type StoredFileLock = (typeof StoredFileLock)[keyof typeof StoredFileLock];

// request() rejects with a SecurityError where the browser gives the page no lock manager, which it does where it
// refuses the page its storage: the step after "obtaining a lock manager" in
// https://w3c.github.io/web-locks/#dom-lockmanager-request (checked 2026-11-29).
const LockRequestRefusal = { Security: WebIdlError.Security } as const;
type LockRequestRefusal = (typeof LockRequestRefusal)[keyof typeof LockRequestRefusal];
const isLockRequestRefusal = createDomExceptionCheck(LockRequestRefusal);

export type ReleaseLock = () => void;

async function requestLock<T>(lock: StoredFileLock, options: LockOptions, whileHeld: () => Promise<T>): Promise<T> {
  let held: [PromiseSettledResult<T>];
  try {
    held = await navigator.locks.request(lock, options, () => Promise.allSettled([Promise.resolve().then(whileHeld)]));
  } catch (cause) {
    if (isLockRequestRefusal(cause, LockRequestRefusal.Security)) throw new StorageRefusedError(cause);
    throw cause;
  }
  const [work] = held;
  if (work.status === "rejected") throw work.reason;
  return work.value;
}

export function holdStoredFileHandles(): Promise<ReleaseLock> {
  return new Promise((held, refused) => {
    requestLock(StoredFileLock.StoredFileHandles, { mode: "shared" }, () => new Promise<void>(held)).catch(refused);
  });
}

function whenAborted(signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal.aborted) resolve();
    signal.addEventListener("abort", () => {
      resolve();
    });
  });
}

// Runs `start` once no other session runs, in this tab or another, and no worker of an earlier session holds a stored
// file, and keeps other sessions out until `ended` aborts. A session that ends before it runs never starts.
export async function runSessionAlone(ended: AbortSignal, start: () => void): Promise<void> {
  try {
    await requestLock(StoredFileLock.OneSessionAtATime, { signal: ended }, async () => {
      await requestLock(StoredFileLock.StoredFileHandles, { signal: ended }, () => Promise.resolve());
      start();
      await whenAborted(ended);
    });
  } catch (cause) {
    if (cause !== ended.reason) throw cause;
  }
}

export async function runWithoutSession<T>(work: () => Promise<T>): Promise<T> {
  return await requestLock(StoredFileLock.OneSessionAtATime, {}, () =>
    requestLock(StoredFileLock.StoredFileHandles, {}, work),
  );
}
