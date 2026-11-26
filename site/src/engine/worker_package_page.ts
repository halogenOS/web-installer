// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PackagePage } from "../wasm/contract.ts";
import type { ChunkOperationKind } from "../wasm/contract_constants.ts";
import { WorkerStoragePage, type StoragePorts } from "./worker_storage_page.ts";

export class WorkerPackagePage extends WorkerStoragePage implements PackagePage {
  readonly #file: FileSystemWritableFileStream;
  readonly #storedName: string | undefined;

  constructor(ports: StoragePorts, file: FileSystemWritableFileStream, storedName: string | undefined) {
    super(ports);
    this.#file = file;
    this.#storedName = storedName;
  }

  writePackage(bytes: Uint8Array<ArrayBuffer>): Promise<void> {
    return this.#file.write(bytes);
  }

  closePackage(): Promise<void> {
    return this.#file.close();
  }

  storedPackageName(): string | undefined {
    return this.#storedName;
  }

  chunkCompressors(): number {
    return this.cpu.count();
  }

  compressChunk(kind: ChunkOperationKind, chunk: Uint8Array<ArrayBuffer>): Promise<Uint8Array> {
    return this.cpu.compress(kind, chunk);
  }

  abortPackage(): Promise<void> {
    return this.#file.abort();
  }
}
