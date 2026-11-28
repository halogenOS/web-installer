// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { CompressionPage } from "../wasm/contract.ts";
import type { ChunkOperationKind } from "../wasm/contract_constants.ts";
import { WorkerStoragePage } from "./worker_storage_page.ts";

export class WorkerCompressionPage extends WorkerStoragePage implements CompressionPage {
  chunkCompressors(): number {
    return this.cpu.count();
  }

  compressChunk(kind: ChunkOperationKind, chunk: Uint8Array<ArrayBuffer>): Promise<Uint8Array> {
    return this.cpu.compress(kind, chunk);
  }
}
