// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { KeptFile, PageFile, PageSink } from "../wasm/contract.ts";
import { SinkFrom, type WritesAtOffsets } from "./sink_from.ts";
import { QUOTA_EXCEEDED, readExactly, writeUntilRefused } from "./sync_transfer.ts";
import { fileHandlesOfThisWorker } from "./worker_file_handles.ts";

const INSTALL_DIRECTORY = "install";

const PACKAGE_DIRECTORY = "package";

export const RUN_RECORD_FILE = "unended-run.json";

const NOT_FOUND = "NotFoundError";

function storageFull(name: string, size: number): DOMException {
  return new DOMException(
    `The browser did not give the stored file ${name} its ${size} bytes.`,
    QUOTA_EXCEEDED,
  );
}

export class SyncFile implements PageFile, WritesAtOffsets {
  readonly #name: string;
  readonly #handle: FileSystemSyncAccessHandle;

  constructor(name: string, handle: FileSystemSyncAccessHandle) {
    this.#name = name;
    this.#handle = handle;
  }

  size(): number {
    return this.#handle.getSize();
  }

  read(offset: number, length: number): Uint8Array {
    const bytes = new Uint8Array(length);
    this.readInto(offset, bytes);
    return bytes;
  }

  readInto(offset: number, target: Uint8Array): void {
    readExactly(this.#handle, target, offset);
  }

  resize(size: number): void {
    this.#handle.truncate(size);
    if (this.#handle.getSize() !== size) throw storageFull(this.#name, size);
  }

  sinkFrom(offset: number): PageSink {
    return new SinkFrom(this, offset);
  }

  writeAt(offset: number, bytes: Uint8Array): void {
    if (writeUntilRefused(this.#handle, bytes, offset) < bytes.length) {
      throw storageFull(this.#name, offset + bytes.length);
    }
  }

  flush(): void {
    this.#handle.flush();
  }

  close(): void {
    fileHandlesOfThisWorker.close(this.#handle);
  }
}

async function openSyncFile(entry: FileSystemFileHandle): Promise<SyncFile> {
  if (entry.createSyncAccessHandle === undefined) {
    throw new Error("This browser cannot write files of the page synchronously.");
  }
  const handle = await fileHandlesOfThisWorker.open(entry.createSyncAccessHandle.bind(entry));
  return new SyncFile(entry.name, handle);
}

async function removeDirectory(root: FileSystemDirectoryHandle, name: string): Promise<void> {
  try {
    await root.removeEntry(name, { recursive: true });
  } catch (cause) {
    if (!(cause instanceof DOMException && cause.name === NOT_FOUND)) throw cause;
  }
}

async function emptyDirectory(name: string): Promise<FileSystemDirectoryHandle> {
  const root = await navigator.storage.getDirectory();
  await removeDirectory(root, name);
  return root.getDirectoryHandle(name, { create: true });
}

export async function createPackageFile(name: string): Promise<FileSystemFileHandle> {
  return (await emptyDirectory(PACKAGE_DIRECTORY)).getFileHandle(name, { create: true });
}

export async function readStoredPackage(name: string): Promise<File> {
  const directory = await (await navigator.storage.getDirectory()).getDirectoryHandle(PACKAGE_DIRECTORY);
  return (await directory.getFileHandle(name)).getFile();
}

export async function openRunRecordFile(): Promise<FileSystemFileHandle> {
  return (await navigator.storage.getDirectory()).getFileHandle(RUN_RECORD_FILE, { create: true });
}

export async function removeRunRecordFile(): Promise<void> {
  await (await navigator.storage.getDirectory()).removeEntry(RUN_RECORD_FILE);
}

export async function storedPackageName(file: FileSystemFileHandle): Promise<string | undefined> {
  return (await (await navigator.storage.getDirectory()).resolve(file)) === null ? undefined : file.name;
}

// The run goes on whatever the browser answers. persist() rejects only with a TypeError, where the page gets no storage
// at all: https://storage.spec.whatwg.org/#dom-storagemanager-persist (checked 2026-11-21).
export async function requestPersistentStorage(): Promise<void> {
  try {
    await navigator.storage.persist();
  } catch (cause) {
    if (!(cause instanceof TypeError)) throw cause;
  }
}

export class InstallStore {
  #directory: Promise<FileSystemDirectoryHandle> | undefined;
  readonly #files = new Map<string, SyncFile>();
  readonly #opening = new Map<string, Promise<SyncFile>>();
  readonly #sessionFiles = new Set<string>();

  #installDirectory(): Promise<FileSystemDirectoryHandle> {
    this.#directory ??= navigator.storage
      .getDirectory()
      .then((root) => root.getDirectoryHandle(INSTALL_DIRECTORY, { create: true }));
    return this.#directory;
  }

  #open(name: string): Promise<SyncFile> {
    const opened = this.#files.get(name);
    if (opened !== undefined) return Promise.resolve(opened);
    return this.#opening.get(name) ?? this.#startOpening(name);
  }

  #startOpening(name: string): Promise<SyncFile> {
    const opening = this.#openHandle(name).finally(() => this.#opening.delete(name));
    this.#opening.set(name, opening);
    return opening;
  }

  async #openHandle(name: string): Promise<SyncFile> {
    const file = await openSyncFile(await (await this.#installDirectory()).getFileHandle(name, { create: true }));
    this.#files.set(name, file);
    return file;
  }

  // A listing may skip entries once the folder changes under it, so the listing ends before any entry goes.
  async keep(names: readonly string[]): Promise<KeptFile[]> {
    const directory = await this.#installDirectory();
    const entries: FileSystemHandle[] = [];
    for await (const entry of directory.values()) entries.push(entry);
    const kept: KeptFile[] = [];
    for (const entry of entries) {
      if (entry.kind === "file" && names.includes(entry.name)) {
        kept.push({ name: entry.name, size: (await this.#open(entry.name)).size() });
      } else {
        await directory.removeEntry(entry.name, { recursive: true });
      }
    }
    return kept;
  }

  async create(name: string, size: number): Promise<void> {
    (await this.#open(name)).resize(size);
  }

  async createSessionFile(name: string, size: number): Promise<void> {
    this.#sessionFiles.add(name);
    await this.create(name, size);
  }

  file(name: string): SyncFile {
    const file = this.#files.get(name);
    if (file === undefined) throw new Error(`The install has no stored file ${name}.`);
    return file;
  }

  async seal(name: string): Promise<File> {
    await this.#close(name);
    return (await (await this.#installDirectory()).getFileHandle(name)).getFile();
  }

  async remove(name: string): Promise<void> {
    await this.#close(name);
    await (await this.#installDirectory()).removeEntry(name);
  }

  // A session file that stays goes at the next run, which keeps only the files it names.
  async removeSessionFiles(): Promise<void> {
    const names = [...this.#sessionFiles];
    this.#sessionFiles.clear();
    await Promise.allSettled(names.map((name) => this.remove(name)));
  }

  async #close(name: string): Promise<void> {
    await Promise.allSettled([this.#opening.get(name)]);
    this.#files.get(name)?.close();
    this.#files.delete(name);
  }
}
