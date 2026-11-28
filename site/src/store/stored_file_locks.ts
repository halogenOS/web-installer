// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

const ONE_SESSION_AT_A_TIME_LOCK = "install session";

// The worker holding the stored files holds it from its first open of a stored file until it has closed them all, and
// the engine worker while it writes the package, both in shared mode.
export const STORED_FILE_HANDLES_LOCK = "stored file handles";

export type ReleaseLock = () => void;

export function holdStoredFileHandles(): Promise<ReleaseLock> {
  return new Promise((held) => {
    void navigator.locks.request(STORED_FILE_HANDLES_LOCK, { mode: "shared" }, () => new Promise<void>(held));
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
    await navigator.locks.request(ONE_SESSION_AT_A_TIME_LOCK, { signal: ended }, async () => {
      await navigator.locks.request(STORED_FILE_HANDLES_LOCK, { signal: ended }, () => undefined);
      start();
      await whenAborted(ended);
    });
  } catch (cause) {
    if (cause !== ended.reason) throw cause;
  }
}

export async function runWithoutSession<T>(work: () => Promise<T>): Promise<T> {
  return await navigator.locks.request(ONE_SESSION_AT_A_TIME_LOCK, () =>
    navigator.locks.request(STORED_FILE_HANDLES_LOCK, work),
  );
}
