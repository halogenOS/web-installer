// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { isRecord } from "../engine/posted_record.ts";
import { openRunRecordFile, removeRunRecordFile } from "./install_store.ts";
import { readExactly } from "./sync_transfer.ts";
import type { WorkerFileHandles } from "./worker_file_handles.ts";

interface UnendedRun {
  readers: number;
}

function readUnendedRun(bytes: Uint8Array): UnendedRun | undefined {
  let parsed: unknown;
  try {
    parsed = JSON.parse(new TextDecoder().decode(bytes));
  } catch (cause) {
    if (cause instanceof SyntaxError) return undefined;
    throw cause;
  }
  if (!isRecord(parsed)) return undefined;
  const { readers } = parsed;
  return typeof readers === "number" && Number.isSafeInteger(readers) && readers > 0 ? { readers } : undefined;
}

// A run keeps the record from its start to its end, so the record that a run finds at its start is one of a run whose
// tab died, with the readers that run had last.
export class UnendedRunRecord {
  readonly readersOfLastRun: number | undefined;
  readonly #handles: WorkerFileHandles;
  readonly #handle: FileSystemSyncAccessHandle;

  private constructor(handles: WorkerFileHandles, handle: FileSystemSyncAccessHandle, readersOfLastRun: number | undefined) {
    this.#handles = handles;
    this.#handle = handle;
    this.readersOfLastRun = readersOfLastRun;
  }

  static async open(handles: WorkerFileHandles): Promise<UnendedRunRecord> {
    const file = await openRunRecordFile();
    let handle: FileSystemSyncAccessHandle;
    try {
      handle = await handles.open(async () => {
        if (file.createSyncAccessHandle === undefined) {
          throw new Error("This browser cannot write files of the page synchronously.");
        }
        return file.createSyncAccessHandle();
      });
    } catch (cause) {
      await removeRunRecordFile();
      throw cause;
    }
    const bytes = new Uint8Array(handle.getSize());
    readExactly(handle, bytes, 0);
    return new UnendedRunRecord(handles, handle, readUnendedRun(bytes)?.readers);
  }

  recordReaders(readers: number): void {
    const record: UnendedRun = { readers };
    const bytes = new TextEncoder().encode(JSON.stringify(record));
    this.#handle.write(bytes, { at: 0 });
    this.#handle.truncate(bytes.length);
    this.#handle.flush();
  }

  async end(): Promise<void> {
    this.#handles.close(this.#handle);
    await removeRunRecordFile();
  }
}
