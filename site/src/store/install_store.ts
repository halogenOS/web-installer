// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { KeptFile, PageFile, PageSink } from "../wasm/contract.ts";
import { FileSystemRefusal, isFileSystemRefusal } from "./file_system_refusal.ts";
import { SinkFrom, type WritesAtOffsets } from "./sink_from.ts";
import { StorageRefusedError } from "./storage_refused_error.ts";
import { readExactly, writeUntilRefused } from "./sync_transfer.ts";
import { fileHandlesOfThisWorker, type WorkerFileHandles } from "./worker_file_handles.ts";

const INSTALL_DIRECTORY = "install";

const PACKAGE_DIRECTORY = "package";

export const RUN_RECORD_FILE = "unended-run.json";

// getDirectory() rejects with a SecurityError where the browser refuses the page its storage:
// https://fs.spec.whatwg.org/#dom-storagemanager-getdirectory (checked 2026-11-29).
async function storageRoot(): Promise<FileSystemDirectoryHandle> {
  try {
    return await navigator.storage.getDirectory();
  } catch (cause) {
    if (isFileSystemRefusal(cause, FileSystemRefusal.Security)) throw new StorageRefusedError(cause);
    throw cause;
  }
}

function storageFull(name: string, size: number): DOMException {
  return new DOMException(
    `The browser did not give the stored file ${name} its ${size} bytes.`,
    FileSystemRefusal.QuotaExceeded,
  );
}

export class SyncFile implements PageFile, WritesAtOffsets {
  readonly #name: string;
  readonly #handle: FileSystemSyncAccessHandle;
  readonly #handles: WorkerFileHandles;

  constructor(name: string, handle: FileSystemSyncAccessHandle, handles: WorkerFileHandles) {
    this.#name = name;
    this.#handle = handle;
    this.#handles = handles;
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
    this.#handles.close(this.#handle);
  }
}

async function openSyncFile(
  handles: WorkerFileHandles,
  name: string,
  entry: () => Promise<FileSystemFileHandle>,
): Promise<SyncFile> {
  const handle = await handles.open(async () => {
    const file = await entry();
    if (file.createSyncAccessHandle === undefined) {
      throw new Error("This browser cannot write files of the page synchronously.");
    }
    return file.createSyncAccessHandle();
  });
  return new SyncFile(name, handle, handles);
}

function isNotFound(cause: unknown): boolean {
  return isFileSystemRefusal(cause, FileSystemRefusal.NotFound);
}

async function removeEntry(root: FileSystemDirectoryHandle, name: string): Promise<void> {
  try {
    await root.removeEntry(name, { recursive: true });
  } catch (cause) {
    if (!isNotFound(cause)) throw cause;
  }
}

async function listFiles(entries: AsyncIterable<FileSystemHandle> | Iterable<FileSystemHandle>): Promise<KeptFile[]> {
  const files: KeptFile[] = [];
  for await (const entry of entries) {
    if (entry instanceof FileSystemFileHandle) files.push({ name: entry.name, size: (await entry.getFile()).size });
    else if (entry instanceof FileSystemDirectoryHandle) files.push(...(await listFiles(entry.values())));
  }
  return files;
}

async function listFilesIn(name: string): Promise<KeptFile[]> {
  let directory: FileSystemDirectoryHandle;
  try {
    directory = await (await storageRoot()).getDirectoryHandle(name);
  } catch (cause) {
    if (!isNotFound(cause)) throw cause;
    return [];
  }
  return listFiles(directory.values());
}

async function entriesOutsideInstallFolder(): Promise<FileSystemHandle[]> {
  const entries: FileSystemHandle[] = [];
  for await (const entry of (await storageRoot()).values()) {
    if (entry.name !== INSTALL_DIRECTORY) entries.push(entry);
  }
  return entries;
}

export async function listFilesOutsideInstallFolder(): Promise<KeptFile[]> {
  return listFiles(await entriesOutsideInstallFolder());
}

// Every entry is tried, and the first refusal is the one thrown. The listing ends before any entry goes, since a
// listing may skip entries once the folder changes under it.
export async function removeEntriesOutsideInstallFolder(): Promise<void> {
  const root = await storageRoot();
  const entries = await entriesOutsideInstallFolder();
  const removals = await Promise.allSettled(entries.map(({ name }) => removeEntry(root, name)));
  for (const removal of removals) if (removal.status === "rejected") throw removal.reason;
}

async function emptyDirectory(name: string): Promise<FileSystemDirectoryHandle> {
  const root = await storageRoot();
  await removeEntry(root, name);
  return root.getDirectoryHandle(name, { create: true });
}

export async function createPackageFile(name: string): Promise<FileSystemFileHandle> {
  return (await emptyDirectory(PACKAGE_DIRECTORY)).getFileHandle(name, { create: true });
}

export async function openRunRecordFile(): Promise<FileSystemFileHandle> {
  return (await storageRoot()).getFileHandle(RUN_RECORD_FILE, { create: true });
}

export async function removeRunRecordFile(): Promise<void> {
  await removeEntry(await storageRoot(), RUN_RECORD_FILE);
}

export async function storedPackageName(file: FileSystemFileHandle): Promise<string | undefined> {
  return (await (await storageRoot()).resolve(file)) === null ? undefined : file.name;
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
  readonly #handles: WorkerFileHandles;
  #directory: Promise<FileSystemDirectoryHandle> | undefined;
  readonly #files = new Map<string, SyncFile>();
  readonly #opening = new Map<string, Promise<SyncFile>>();
  readonly #sessionFiles = new Set<string>();

  constructor(handles: WorkerFileHandles = fileHandlesOfThisWorker) {
    this.#handles = handles;
  }

  #installDirectory(): Promise<FileSystemDirectoryHandle> {
    this.#directory ??= storageRoot().then((root) => root.getDirectoryHandle(INSTALL_DIRECTORY, { create: true }));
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
    const file = await openSyncFile(this.#handles, name, async () =>
      (await this.#installDirectory()).getFileHandle(name, { create: true }),
    );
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
      if (entry instanceof FileSystemFileHandle && names.includes(entry.name)) {
        kept.push({ name: entry.name, size: (await this.#open(entry.name)).size() });
      } else {
        await directory.removeEntry(entry.name, { recursive: true });
      }
    }
    return kept;
  }

  list(): Promise<KeptFile[]> {
    return listFilesIn(INSTALL_DIRECTORY);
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
