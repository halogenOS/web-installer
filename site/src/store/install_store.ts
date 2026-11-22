// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { KeptFile, PageFile, PageSink } from "../wasm/contract.ts";
import { SyncAccessMode } from "./sync_access_mode.ts";
import { QUOTA_EXCEEDED, readExactly, writeUntilRefused } from "./sync_transfer.ts";

const INSTALL_DIRECTORY = "install";

const PACKAGE_DIRECTORY = "package";

const NOT_FOUND = "NotFoundError";

function storageFull(name: string, size: number): DOMException {
  return new DOMException(
    `The browser did not give the stored file ${name} its ${size} bytes.`,
    QUOTA_EXCEEDED,
  );
}

class SinkFrom implements PageSink {
  readonly #file: SyncFile;
  #end: number;

  constructor(file: SyncFile, offset: number) {
    this.#file = file;
    this.#end = offset;
  }

  write(bytes: Uint8Array): number {
    this.#file.writeAt(this.#end, bytes);
    this.#end += bytes.length;
    return bytes.length;
  }

  flush(): void {
    this.#file.flush();
  }
}

export class SyncFile implements PageFile {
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
    readExactly(this.#handle, bytes, offset);
    return bytes;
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
    this.#handle.close();
  }
}

async function openSyncFile(entry: FileSystemFileHandle, mode: SyncAccessMode): Promise<SyncFile> {
  if (entry.createSyncAccessHandle === undefined) {
    throw new Error("This browser cannot write files of the page synchronously.");
  }
  return new SyncFile(entry.name, await entry.createSyncAccessHandle({ mode }));
}

export async function openSharedFile(name: string): Promise<SyncFile> {
  const directory = await (await navigator.storage.getDirectory()).getDirectoryHandle(INSTALL_DIRECTORY);
  return openSyncFile(await directory.getFileHandle(name), SyncAccessMode.ReadWriteUnsafe);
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

interface OpenedFile {
  file: SyncFile;
  mode: SyncAccessMode;
}

interface OpeningFile {
  file: Promise<SyncFile>;
  mode: SyncAccessMode;
}

export class InstallStore {
  #directory: Promise<FileSystemDirectoryHandle> | undefined;
  readonly #files = new Map<string, OpenedFile>();
  readonly #opening = new Map<string, OpeningFile>();

  #installDirectory(): Promise<FileSystemDirectoryHandle> {
    this.#directory ??= navigator.storage
      .getDirectory()
      .then((root) => root.getDirectoryHandle(INSTALL_DIRECTORY, { create: true }));
    return this.#directory;
  }

  #open(name: string, mode: SyncAccessMode): Promise<SyncFile> {
    const opened = this.#files.get(name);
    if (opened?.mode === mode) return Promise.resolve(opened.file);
    const earlier = this.#opening.get(name);
    if (earlier?.mode === mode) return earlier.file;
    const opening: OpeningFile = {
      file: this.#openAfter(earlier, name, mode).finally(() => {
        if (this.#opening.get(name) === opening) this.#opening.delete(name);
      }),
      mode,
    };
    this.#opening.set(name, opening);
    return opening.file;
  }

  async #openAfter(earlier: OpeningFile | undefined, name: string, mode: SyncAccessMode): Promise<SyncFile> {
    await Promise.allSettled([earlier?.file]);
    return this.#createHandle(name, mode);
  }

  async #createHandle(name: string, mode: SyncAccessMode): Promise<SyncFile> {
    this.#close(name);
    const entry = await (await this.#installDirectory()).getFileHandle(name, { create: true });
    const file = await openSyncFile(entry, mode);
    this.#files.set(name, { file, mode });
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
        kept.push({ name: entry.name, size: (await this.#open(entry.name, SyncAccessMode.ReadWrite)).size() });
      } else {
        await directory.removeEntry(entry.name, { recursive: true });
      }
    }
    return kept;
  }

  async create(name: string, size: number): Promise<void> {
    (await this.#open(name, SyncAccessMode.ReadWrite)).resize(size);
  }

  async createShared(name: string, size: number): Promise<void> {
    (await this.#open(name, SyncAccessMode.ReadWriteUnsafe)).resize(size);
  }

  file(name: string): SyncFile {
    const opened = this.#files.get(name);
    if (opened === undefined) throw new Error(`The install has no stored file ${name}.`);
    return opened.file;
  }

  async seal(name: string): Promise<File> {
    this.#close(name);
    return (await (await this.#installDirectory()).getFileHandle(name)).getFile();
  }

  async remove(name: string): Promise<void> {
    this.#close(name);
    await (await this.#installDirectory()).removeEntry(name);
  }

  #close(name: string): void {
    this.#files.get(name)?.file.close();
    this.#files.delete(name);
  }

  async removeAll(): Promise<void> {
    for (const { file } of this.#files.values()) file.close();
    this.#files.clear();
    await removeDirectory(await navigator.storage.getDirectory(), INSTALL_DIRECTORY);
  }
}
