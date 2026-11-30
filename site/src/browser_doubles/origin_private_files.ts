// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import type { TestContext } from "node:test";
import { createDomExceptionCheck } from "../browser_errors/dom_exception_check.ts";
import { failWhenIdle } from "./event_loop.ts";
import { provideGlobal } from "./globals.ts";
import { BrowserWebIdlError } from "./web_idl_error.ts";

// The steps and error names follow the File System standard, https://fs.spec.whatwg.org/ (read 2026-11-19, the names
// checked again 2026-11-30).
export const BrowserFileSystemError = {
  NotFound: BrowserWebIdlError.NotFound,
  TypeMismatch: BrowserWebIdlError.TypeMismatch,
  InvalidModification: BrowserWebIdlError.InvalidModification,
  NoModificationAllowed: BrowserWebIdlError.NoModificationAllowed,
  InvalidState: BrowserWebIdlError.InvalidState,
  QuotaExceeded: BrowserWebIdlError.QuotaExceeded,
  Security: BrowserWebIdlError.Security,
} as const;
export type BrowserFileSystemError = (typeof BrowserFileSystemError)[keyof typeof BrowserFileSystemError];

function refusal(name: BrowserFileSystemError, message: string): DOMException {
  return new DOMException(message, name);
}

export const isBrowserFileSystemError = createDomExceptionCheck(BrowserFileSystemError);

export const FileLock = {
  WritableStreams: "writable streams",
  AccessHandle: "an access handle",
} as const;
export type FileLock = (typeof FileLock)[keyof typeof FileLock];

export function heldFileRefusal(name: string, lock: FileLock): DOMException {
  return refusal(BrowserFileSystemError.NoModificationAllowed, `${name} is open with ${lock}.`);
}

const LOCK_SHARED: Record<FileLock, boolean> = {
  [FileLock.WritableStreams]: true,
  [FileLock.AccessHandle]: false,
};

interface HeldLock {
  lock: FileLock;
  holders: number;
}

class SyncHandleDouble implements FileSystemSyncAccessHandle {
  readonly #file: FileDouble;
  readonly #files: OriginPrivateFiles;
  #closed = false;
  #cursor = 0;

  constructor(file: FileDouble, files: OriginPrivateFiles) {
    this.#file = file;
    this.#files = files;
  }

  read(buffer: Uint8Array, options?: { at: number }): number {
    this.#requireOpen();
    const at = options?.at ?? this.#cursor;
    const found = this.#file.bytes.subarray(at, at + buffer.length);
    buffer.set(found);
    this.#cursor = at + found.length;
    return found.length;
  }

  write(buffer: Uint8Array, options?: { at: number }): number {
    this.#requireOpen();
    const at = options?.at ?? this.#cursor;
    this.#resize(Math.max(this.#file.bytes.length, at + buffer.length));
    this.#file.bytes.set(buffer, at);
    this.#cursor = at + buffer.length;
    return buffer.length;
  }

  truncate(size: number): void {
    this.#requireOpen();
    this.#resize(size);
    this.#cursor = Math.min(this.#cursor, size);
  }

  getSize(): number {
    this.#requireOpen();
    return this.#file.bytes.length;
  }

  flush(): void {
    this.#requireOpen();
  }

  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    this.#file.release();
  }

  #requireOpen(): void {
    if (this.#closed) throw refusal(BrowserFileSystemError.InvalidState, "The access handle is closed.");
  }

  #resize(size: number): void {
    if (size - this.#file.bytes.length > this.#files.room()) {
      throw refusal(BrowserFileSystemError.QuotaExceeded, `${this.#file.name} cannot grow to ${String(size)} bytes.`);
    }
    const resized = new Uint8Array(size);
    resized.set(this.#file.bytes.subarray(0, size));
    this.#file.bytes = resized;
  }
}

// A writable stream writes into a swap file, which replaces the file once the stream closes. Aborting the stream drops
// the swap file.
class WritableFileDouble extends WritableStream<FileSystemWriteChunkType> implements FileSystemWritableFileStream {
  constructor(file: FileDouble, files: OriginPrivateFiles) {
    const swap: Uint8Array<ArrayBuffer>[] = [];
    let swapSize = 0;
    const addToSwap = (chunk: FileSystemWriteChunkType): void => {
      if (!(chunk instanceof Uint8Array)) throw new TypeError("The tests write bytes only.");
      if (swapSize + chunk.length > files.room()) {
        const size = String(swapSize + chunk.length);
        throw refusal(BrowserFileSystemError.QuotaExceeded, `The swap file of ${file.name} cannot grow to ${size} bytes.`);
      }
      swap.push(new Uint8Array(chunk));
      swapSize += chunk.length;
    };
    super({
      // A failed write errors the stream, which ends it without an abort.
      write: (chunk) => {
        try {
          addToSwap(chunk);
        } catch (failure) {
          file.release();
          throw failure;
        }
      },
      close: async () => {
        file.bytes = new Uint8Array(await new Blob(swap).arrayBuffer());
        file.release();
      },
      abort: () => {
        file.release();
      },
    });
  }

  async write(data: FileSystemWriteChunkType): Promise<void> {
    const writer = this.getWriter();
    try {
      await writer.write(data);
    } finally {
      writer.releaseLock();
    }
  }

  seek(): Promise<void> {
    return Promise.reject(new Error("The tests do not seek in a writable stream."));
  }

  truncate(): Promise<void> {
    return Promise.reject(new Error("The tests do not truncate a writable stream."));
  }
}

class FileDouble implements FileSystemFileHandle {
  readonly kind = "file";
  readonly name: string;
  bytes = new Uint8Array(0);
  readonly #files: OriginPrivateFiles;
  #held: HeldLock | undefined;
  readonly #unlockWaits: (() => void)[] = [];

  constructor(name: string, files: OriginPrivateFiles) {
    this.name = name;
    this.#files = files;
  }

  isSameEntry(other: FileSystemHandle): Promise<boolean> {
    return Promise.resolve(other === this);
  }

  getFile(): Promise<File> {
    return Promise.resolve(new File([this.bytes], this.name));
  }

  // Locks follow https://fs.spec.whatwg.org/#file-entry-lock-take (read 2026-11-21). Writable streams share a lock, and
  // an access handle takes the lock alone.
  createWritable(): Promise<FileSystemWritableFileStream> {
    const refused = this.#take(FileLock.WritableStreams);
    if (refused !== undefined) return Promise.reject(refused);
    return Promise.resolve(new WritableFileDouble(this, this.#files));
  }

  createSyncAccessHandle(): Promise<FileSystemSyncAccessHandle> {
    const refused = this.#take(FileLock.AccessHandle);
    if (refused !== undefined) return Promise.reject(refused);
    return Promise.resolve(new SyncHandleDouble(this, this.#files));
  }

  lockRefusal(): DOMException | undefined {
    if (this.#held === undefined) return undefined;
    return heldFileRefusal(this.name, this.#held.lock);
  }

  unlocked(): Promise<void> {
    if (this.lockRefusal() === undefined) return Promise.resolve();
    return new Promise((resolve) => {
      this.#unlockWaits.push(resolve);
    });
  }

  release(): void {
    if (this.#held === undefined) return;
    this.#held.holders -= 1;
    if (this.#held.holders > 0) return;
    this.#held = undefined;
    for (const resolve of this.#unlockWaits.splice(0)) resolve();
  }

  size(): number {
    return this.bytes.length;
  }

  markRemoved(): void {
    this.bytes = new Uint8Array(0);
  }

  #take(lock: FileLock): DOMException | undefined {
    if (this.#held === undefined) {
      this.#held = { lock, holders: 1 };
      return undefined;
    }
    if (this.#held.lock !== lock || !LOCK_SHARED[lock]) return this.lockRefusal();
    this.#held.holders += 1;
    return undefined;
  }
}

type EntryDouble = DirectoryDouble | FileDouble;

export const EntryOperation = {
  GetFileHandle: "getFileHandle",
  RemoveEntry: "removeEntry",
} as const;
export type EntryOperation = (typeof EntryOperation)[keyof typeof EntryOperation];

interface OperationHold {
  reach: () => void;
  released: Promise<void>;
}

export interface HeldOperation {
  whenReached(): Promise<void>;
  release(): void;
}

class DirectoryDouble implements FileSystemDirectoryHandle {
  readonly kind = "directory";
  readonly name: string;
  readonly #files: OriginPrivateFiles;
  readonly #entries = new Map<string, EntryDouble>();
  #removed = false;

  constructor(name: string, files: OriginPrivateFiles) {
    this.name = name;
    this.#files = files;
  }

  isSameEntry(other: FileSystemHandle): Promise<boolean> {
    return Promise.resolve(other === this);
  }

  async getDirectoryHandle(name: string, options?: FileSystemGetDirectoryOptions): Promise<FileSystemDirectoryHandle> {
    return this.#child(name, options?.create, DirectoryDouble, () => new DirectoryDouble(name, this.#files));
  }

  async getFileHandle(name: string, options?: FileSystemGetFileOptions): Promise<FileSystemFileHandle> {
    await this.#files.waitWhileHeld(EntryOperation.GetFileHandle, name);
    return this.#child(name, options?.create, FileDouble, () => new FileDouble(name, this.#files));
  }

  // The standard leaves the refusal of a file with an open access handle to the file system. Chromium refuses it with
  // NoModificationAllowedError.
  async removeEntry(name: string, options?: FileSystemRemoveOptions): Promise<void> {
    await this.#files.waitWhileHeld(EntryOperation.RemoveEntry, name);
    const entry = this.#entries.get(name);
    if (this.#removed || entry === undefined) throw refusal(BrowserFileSystemError.NotFound, `${name} does not exist.`);
    if (entry instanceof DirectoryDouble && entry.#entries.size > 0 && options?.recursive !== true) {
      throw refusal(BrowserFileSystemError.InvalidModification, `${name} is a folder with entries.`);
    }
    const refused = entry.lockRefusal();
    if (refused !== undefined) throw refused;
    this.#entries.delete(name);
    entry.markRemoved();
  }

  async resolve(possibleDescendant: FileSystemHandle): Promise<string[] | null> {
    return this.#pathTo(possibleDescendant) ?? null;
  }

  async *entries(): FileSystemDirectoryHandleAsyncIterator<[string, FileSystemHandle]> {
    this.#requirePresent();
    for (const entry of this.#entries) yield entry;
  }

  async *keys(): FileSystemDirectoryHandleAsyncIterator<string> {
    this.#requirePresent();
    for (const name of this.#entries.keys()) yield name;
  }

  async *values(): FileSystemDirectoryHandleAsyncIterator<FileSystemHandle> {
    this.#requirePresent();
    for (const entry of this.#entries.values()) yield entry;
  }

  [Symbol.asyncIterator](): FileSystemDirectoryHandleAsyncIterator<[string, FileSystemHandle]> {
    return this.entries();
  }

  lockRefusal(): DOMException | undefined {
    for (const entry of this.#entries.values()) {
      const refused = entry.lockRefusal();
      if (refused !== undefined) return refused;
    }
    return undefined;
  }

  size(): number {
    return [...this.#entries.values()].reduce((sum, entry) => sum + entry.size(), 0);
  }

  markRemoved(): void {
    this.#removed = true;
    for (const entry of this.#entries.values()) entry.markRemoved();
    this.#entries.clear();
  }

  #requirePresent(): void {
    if (this.#removed) throw refusal(BrowserFileSystemError.NotFound, `The folder ${this.name} was removed.`);
  }

  #child<E extends EntryDouble>(
    name: string,
    create: boolean | undefined,
    kind: abstract new (...parts: never[]) => E,
    make: () => E,
  ): E {
    this.#requirePresent();
    const found = this.#entries.get(name);
    if (found === undefined) {
      if (create !== true) throw refusal(BrowserFileSystemError.NotFound, `${name} does not exist.`);
      const made = make();
      this.#entries.set(name, made);
      return made;
    }
    if (!(found instanceof kind)) throw refusal(BrowserFileSystemError.TypeMismatch, `${name} is a ${found.kind}.`);
    return found;
  }

  #pathTo(target: FileSystemHandle): string[] | undefined {
    if (target === this) return [];
    for (const [name, entry] of this.#entries) {
      const rest = entry instanceof DirectoryDouble ? entry.#pathTo(target) : entry === target ? [] : undefined;
      if (rest !== undefined) return [name, ...rest];
    }
    return undefined;
  }
}

// Room for every file a test stores.
export const ROOMY_QUOTA = 1 << 20;

export function storageRefusal(): DOMException {
  return refusal(BrowserFileSystemError.Security, "Storage directory access is denied.");
}

export class OriginPrivateFiles {
  readonly root: FileSystemDirectoryHandle;
  persistRequests = 0;
  readonly #directory: DirectoryDouble;
  readonly #quota: number;
  readonly #holds: Record<EntryOperation, Map<string, OperationHold>> = {
    [EntryOperation.GetFileHandle]: new Map(),
    [EntryOperation.RemoveEntry]: new Map(),
  };
  #storageRefused = false;

  constructor(quota: number) {
    this.#quota = quota;
    this.#directory = new DirectoryDouble("", this);
    this.root = this.#directory;
  }

  room(): number {
    return this.#quota - this.#directory.size();
  }

  // The next such operation on an entry of that name, in any folder, waits until the test releases it.
  hold(operation: EntryOperation, name: string): HeldOperation {
    let reach: () => void = () => undefined;
    const reached = new Promise<void>((resolve) => {
      reach = resolve;
    });
    let release: () => void = () => undefined;
    const released = new Promise<void>((resolve) => {
      release = resolve;
    });
    this.#holds[operation].set(name, { reach, released });
    return { whenReached: () => failWhenIdle(reached), release };
  }

  async waitWhileHeld(operation: EntryOperation, name: string): Promise<void> {
    const hold = this.#holds[operation].get(name);
    if (hold === undefined) return;
    this.#holds[operation].delete(name);
    hold.reach();
    await hold.released;
  }

  // getDirectory() rejects only with a SecurityError, where the browser refuses the page its storage:
  // https://fs.spec.whatwg.org/#dom-storagemanager-getdirectory (checked 2026-11-30).
  rejectGetDirectory(context: TestContext): void {
    this.#storageRefused = true;
    context.after(() => {
      this.#storageRefused = false;
    });
  }

  rootDirectory(): Promise<FileSystemDirectoryHandle> {
    return this.#storageRefused ? Promise.reject(storageRefusal()) : Promise.resolve(this.root);
  }

  // A Firefox 160 private window answers persist() with false while it refuses getDirectory() (measured 2026-11-30),
  // where the Storage Standard rejects persist() with a TypeError:
  // https://storage.spec.whatwg.org/#dom-storagemanager-persist (checked 2026-11-30).
  requestPersistence(): Promise<boolean> {
    this.persistRequests += 1;
    return Promise.resolve(!this.#storageRefused);
  }
}

export function provideOriginPrivateFiles(context: TestContext, quota: number): OriginPrivateFiles {
  const files = new OriginPrivateFiles(quota);
  const storage: StorageManager = {
    estimate: () => Promise.reject(new Error("The page does not read a storage estimate.")),
    getDirectory: () => files.rootDirectory(),
    persist: () => files.requestPersistence(),
    persisted: () => Promise.reject(new Error("The page does not read whether the storage for this origin persists.")),
  };
  provideGlobal(context, navigator, "storage", storage);
  provideGlobal(context, globalThis, "FileSystemFileHandle", FileDouble);
  provideGlobal(context, globalThis, "FileSystemDirectoryHandle", DirectoryDouble);
  return files;
}

export async function readStoredFile(directory: FileSystemDirectoryHandle, name: string): Promise<Uint8Array> {
  return new Uint8Array(await (await (await directory.getFileHandle(name)).getFile()).arrayBuffer());
}

export async function writeStoredFile(file: FileSystemFileHandle, bytes: Uint8Array<ArrayBuffer>): Promise<void> {
  assert.ok(file.createSyncAccessHandle !== undefined);
  const handle = await file.createSyncAccessHandle();
  handle.write(bytes);
  handle.close();
}

export function fileUnlocked(handle: FileSystemFileHandle): Promise<void> {
  assert.ok(handle instanceof FileDouble);
  return failWhenIdle(handle.unlocked());
}

export async function entryNames(directory: FileSystemDirectoryHandle): Promise<string[]> {
  const names: string[] = [];
  for await (const name of directory.keys()) names.push(name);
  return names.sort();
}
