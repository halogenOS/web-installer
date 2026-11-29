// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PackagePage, Progress } from "../wasm/contract.ts";
import { Stage } from "../wasm/contract_constants.ts";
import { WorkerMessageKind } from "./messages.ts";
import { WorkerCompressionPage } from "./worker_compression_page.ts";
import type { StoragePorts } from "./worker_storage_page.ts";

export class WorkerPackagePage extends WorkerCompressionPage implements PackagePage {
  readonly #file: FileSystemWritableFileStream;
  readonly #storedName: string | undefined;
  readonly #zipToHandOver: FileSystemFileHandle | undefined;
  #savedZip: File | undefined;

  constructor(
    ports: StoragePorts,
    file: FileSystemWritableFileStream,
    storedName: string | undefined,
    zipToHandOver: FileSystemFileHandle | undefined,
  ) {
    super(ports);
    this.#file = file;
    this.#storedName = storedName;
    this.#zipToHandOver = zipToHandOver;
  }

  writePackage(bytes: Uint8Array<ArrayBuffer>): Promise<void> {
    return this.#file.write(bytes);
  }

  async closePackage(): Promise<void> {
    await this.#file.close();
    this.#savedZip = await this.#zipToHandOver?.getFile();
  }

  storedPackageName(): string | undefined {
    return this.#storedName;
  }

  override report(progress: Progress): void {
    if (progress.stage === Stage.PackageSaved) {
      this.post({ kind: WorkerMessageKind.PackageSaved, progress, storedZip: this.#savedZip });
    } else {
      super.report(progress);
    }
  }
}
