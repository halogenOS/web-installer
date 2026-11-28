// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PackagePage } from "../wasm/contract.ts";
import { WorkerCompressionPage } from "./worker_compression_page.ts";
import type { StoragePorts } from "./worker_storage_page.ts";

export class WorkerPackagePage extends WorkerCompressionPage implements PackagePage {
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
}
