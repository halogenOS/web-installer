// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { failWhenIdle } from "../browser_doubles/event_loop.ts";
import { WorkerScopeDouble } from "../browser_doubles/web_workers.ts";
import { CompressionEngineDouble, compressionWorkerPort } from "../engine_doubles/compression_worker_double.ts";
import { ChunkOperationKind } from "../wasm/contract.ts";
import { CompressionReplyKind, readCompressionReply, type CompressionReply } from "./compression_messages.ts";
import { runCompressionWorker } from "./compression_worker.ts";
import { UnreadableMessageError } from "./messages.ts";

// The engine worker holds one end of a channel. The page handed the other end to the compression worker.
class EngineWorkerEnd {
  readonly #port: MessagePort;
  readonly #replies: ((reply: CompressionReply) => void)[] = [];

  constructor(port: MessagePort) {
    this.#port = port;
    port.onmessage = (event: MessageEvent<unknown>) => {
      const reply = readCompressionReply(event.data);
      assert.ok(reply !== undefined, "The compression worker sent a reply that the engine worker cannot read.");
      const waiting = this.#replies.shift();
      assert.ok(waiting !== undefined, "The compression worker sent a reply that nothing waits for.");
      waiting(reply);
    };
  }

  send(message: object): Promise<CompressionReply> {
    const replied = failWhenIdle(
      new Promise<CompressionReply>((resolve) => {
        this.#replies.push(resolve);
      }),
    );
    this.#port.postMessage(message);
    return replied;
  }
}

function workerOnChannel(context: TestContext, engine: CompressionEngineDouble): EngineWorkerEnd {
  return new EngineWorkerEnd(compressionWorkerPort(context, engine));
}

test("each chunk sent on a port comes back compressed by the engine", async (context) => {
  const engine = new CompressionEngineDouble();
  const engineWorker = workerOnChannel(context, engine);
  const first = await engineWorker.send({ kind: ChunkOperationKind.ReplaceXz, bytes: new Uint8Array([1, 2, 3]) });
  const second = await engineWorker.send({ kind: ChunkOperationKind.ReplaceBz, bytes: new Uint8Array([4, 5]) });
  assert.deepEqual(
    [first, second],
    [
      { kind: CompressionReplyKind.Compressed, bytes: new Uint8Array([3, 2, 1]) },
      { kind: CompressionReplyKind.Compressed, bytes: new Uint8Array([5, 4]) },
    ],
  );
  assert.deepEqual(engine.compressedKinds, [ChunkOperationKind.ReplaceXz, ChunkOperationKind.ReplaceBz]);
});

test("an engine failure comes back with its name and message", async (context) => {
  const engine = new CompressionEngineDouble();
  const engineWorker = workerOnChannel(context, engine);
  const chunk = { kind: ChunkOperationKind.ReplaceXz, bytes: new Uint8Array([1]) };
  engine.failure = new RangeError("The chunk is larger than a block.");
  const thrownError = await engineWorker.send(chunk);
  engine.failure = "The encoder ran out of memory.";
  const thrownText = await engineWorker.send(chunk);
  assert.deepEqual(
    [thrownError, thrownText],
    [
      { kind: CompressionReplyKind.Failed, name: "RangeError", message: "The chunk is larger than a block." },
      { kind: CompressionReplyKind.Failed, name: "Error", message: "The encoder ran out of memory." },
    ],
  );
});

test("a chunk that the worker cannot read comes back failed, and the engine compresses nothing", async (context) => {
  const engine = new CompressionEngineDouble();
  const reply = await workerOnChannel(context, engine).send({ kind: "deflate", bytes: new Uint8Array([1]) });
  // The message is text for people, so the test checks only the name of the failure.
  assert.ok(reply.kind === CompressionReplyKind.Failed);
  assert.equal(reply.name, "UnreadableMessageError");
  assert.deepEqual(engine.compressedKinds, []);
});

test("anything but a port sent to the worker makes the worker throw, and the engine stays unloaded", () => {
  const scope = new WorkerScopeDouble<never>();
  const engine = new CompressionEngineDouble();
  runCompressionWorker(scope, engine);
  assert.throws(() => {
    scope.receive({ kind: ChunkOperationKind.Replace });
  }, UnreadableMessageError);
  assert.equal(engine.loads, 0);
});
