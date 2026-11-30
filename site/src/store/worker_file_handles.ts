// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { FileSystemRefusal } from "./file_system_refusal.ts";
import { holdStoredFileHandles, type ReleaseLock } from "./stored_file_locks.ts";

function workerClosedItsFiles(): DOMException {
  return new DOMException("The worker closed its stored files before it ended.", FileSystemRefusal.InvalidState);
}

function ignoreRejectionThatEveryOpenAlreadyGot(): undefined {
  return undefined;
}

// Chromium releases the access handles of a terminated worker only some time after its Web Locks, and refuses to
// remove a file that such a handle still holds (measured 2026-11-26 in Chromium 158: 59 of 60 removals right after the
// lock of the terminated worker was free failed with NoModificationAllowedError). So a worker closes every handle
// itself, and only then lets go of the lock.
export class WorkerFileHandles {
  readonly #open = new Set<FileSystemSyncAccessHandle>();
  readonly #opening = new Set<Promise<FileSystemSyncAccessHandle>>();
  #lock: Promise<ReleaseLock> | undefined;
  #closed = false;

  open(create: () => Promise<FileSystemSyncAccessHandle>): Promise<FileSystemSyncAccessHandle> {
    const opening = this.#openWhileHeld(create);
    this.#opening.add(opening);
    const forget = (): void => {
      this.#opening.delete(opening);
    };
    void opening.then(forget, forget);
    return opening;
  }

  close(handle: FileSystemSyncAccessHandle): void {
    this.#open.delete(handle);
    handle.close();
  }

  async closeAll(): Promise<void> {
    this.#closed = true;
    await Promise.allSettled(this.#opening);
    for (const handle of this.#open) handle.close();
    this.#open.clear();
    (await this.#lock?.catch(ignoreRejectionThatEveryOpenAlreadyGot))?.();
  }

  async #openWhileHeld(create: () => Promise<FileSystemSyncAccessHandle>): Promise<FileSystemSyncAccessHandle> {
    this.#lock ??= holdStoredFileHandles();
    await this.#lock;
    if (this.#closed) throw workerClosedItsFiles();
    const handle = await create();
    if (this.#closed) {
      handle.close();
      throw workerClosedItsFiles();
    }
    this.#open.add(handle);
    return handle;
  }
}

export const fileHandlesOfThisWorker = new WorkerFileHandles();

export function endWorkerOnceItsFilesAreClosed(worker: { close(): void }, handles: WorkerFileHandles): void {
  void handles.closeAll().then(() => {
    worker.close();
  });
}
