// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { TestContext } from "node:test";
import { WorkerScopeDouble } from "../browser_doubles/web_workers.ts";
import { runCompressionWorker, type CompressionEngineExports } from "../engine/compression_worker.ts";
import type { ChunkOperationKind } from "../wasm/contract.ts";

export class CompressionEngineDouble implements CompressionEngineExports {
  loads = 0;
  readonly compressedKinds: ChunkOperationKind[] = [];
  failure: Error | string | undefined;

  init = (): Promise<WebAssembly.Exports> => {
    this.loads += 1;
    return Promise.resolve({});
  };

  compressChunk = (kind: ChunkOperationKind, chunk: Uint8Array): Uint8Array<ArrayBuffer> => {
    if (this.loads === 0) throw new Error("The engine was called before it was loaded.");
    if (this.failure !== undefined) throw this.failure;
    this.compressedKinds.push(kind);
    return new Uint8Array(chunk).reverse();
  };
}

// Starts the compression worker on the engine and returns the end of its channel that the page hands to the engine
// worker.
export function compressionWorkerPort(context: TestContext, engine: CompressionEngineDouble): MessagePort {
  const channel = new MessageChannel();
  context.after(() => {
    channel.port1.close();
    channel.port2.close();
  });
  const scope = new WorkerScopeDouble<never>();
  runCompressionWorker(scope, engine);
  scope.receive(channel.port1);
  return channel.port2;
}
