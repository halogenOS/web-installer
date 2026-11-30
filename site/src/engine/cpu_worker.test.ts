// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { failWhenIdle } from "../browser_doubles/event_loop.ts";
import { WorkerScopeDouble } from "../browser_doubles/web_workers.ts";
import { COMPILED_ENGINE } from "../engine_doubles/compiled_engine.ts";
import { CpuEngineDouble, cpuWorkerPort } from "../engine_doubles/cpu_worker_double.ts";
import { ChunkOperationKind, JobOutcomeKind } from "../wasm/contract_constants.ts";
import { CpuReplyKind, CpuTaskKind, readCpuReply, type CpuReply } from "./cpu_messages.ts";
import { runCpuWorker } from "./cpu_worker.ts";
import { UnreadableMessageError } from "./messages.ts";

const JOB = { build_image: { partition: "vendor" } };
const ENDS: readonly CpuReply["kind"][] = [
  CpuReplyKind.Compressed,
  CpuReplyKind.JobDone,
  CpuReplyKind.Failed,
  CpuReplyKind.MemoryRefused,
];

class EngineWorkerEnd {
  readonly #port: MessagePort;
  readonly #arrived: CpuReply[] = [];
  #ended: ((replies: CpuReply[]) => void) | undefined;

  constructor(port: MessagePort) {
    this.#port = port;
    port.onmessage = (event: MessageEvent<unknown>) => {
      const reply = readCpuReply(event.data);
      assert.ok(reply !== undefined, "The processor worker sent a reply that the engine worker cannot read.");
      this.#arrived.push(reply);
      if (!ENDS.includes(reply.kind)) return;
      const ended = this.#ended;
      assert.ok(ended !== undefined, "The processor worker ended a task that nothing waits for.");
      this.#ended = undefined;
      ended(this.#arrived.splice(0));
    };
  }

  send(message: object): Promise<CpuReply[]> {
    const replied = failWhenIdle(
      new Promise<CpuReply[]>((resolve) => {
        this.#ended = resolve;
      }),
    );
    this.#port.postMessage(message);
    return replied;
  }
}

function workerOnChannel(
  context: TestContext,
  engine: CpuEngineDouble,
  scope = new WorkerScopeDouble<never>(),
): EngineWorkerEnd {
  return new EngineWorkerEnd(cpuWorkerPort(context, engine, scope));
}

function compress(operation: ChunkOperationKind, bytes: number[]): object {
  return { kind: CpuTaskKind.Compress, operation, bytes: new Uint8Array(bytes), memoryToHold: 0 };
}

test("each chunk sent on a port comes back compressed by the engine", async (context) => {
  const engine = new CpuEngineDouble();
  const engineWorker = workerOnChannel(context, engine);
  const first = await engineWorker.send(compress(ChunkOperationKind.ReplaceXz, [1, 2, 3]));
  const second = await engineWorker.send(compress(ChunkOperationKind.ReplaceBz, [4, 5]));
  assert.deepEqual(
    [first, second],
    [
      [{ kind: CpuReplyKind.Compressed, bytes: new Uint8Array([3, 2, 1]) }],
      [{ kind: CpuReplyKind.Compressed, bytes: new Uint8Array([5, 4]) }],
    ],
  );
  assert.deepEqual(engine.compressedKinds, [ChunkOperationKind.ReplaceXz, ChunkOperationKind.ReplaceBz]);
});

test("a processor worker loads the engine compiled on the page once, at its first task", async (context) => {
  const engine = new CpuEngineDouble();
  const engineWorker = workerOnChannel(context, engine);
  assert.deepEqual(engine.loadedEngines, []);
  await engineWorker.send(compress(ChunkOperationKind.ReplaceXz, [1]));
  await engineWorker.send(compress(ChunkOperationKind.ReplaceXz, [2]));
  assert.deepEqual(engine.loadedEngines, [COMPILED_ENGINE]);
});

test("an engine failure comes back with its name and message", async (context) => {
  const engine = new CpuEngineDouble();
  const engineWorker = workerOnChannel(context, engine);
  const chunk = compress(ChunkOperationKind.ReplaceXz, [1]);
  engine.failure = new RangeError("The chunk is larger than a block.");
  const thrownError = await engineWorker.send(chunk);
  engine.failure = "The encoder ran out of memory.";
  const thrownText = await engineWorker.send(chunk);
  assert.deepEqual(
    [thrownError, thrownText],
    [
      [{ kind: CpuReplyKind.Failed, name: RangeError.name, message: "The chunk is larger than a block." }],
      [{ kind: CpuReplyKind.Failed, name: Error.name, message: "The encoder ran out of memory." }],
    ],
  );
});

test("a task that the worker cannot read comes back failed, and the engine works on nothing", async (context) => {
  const engine = new CpuEngineDouble();
  const [reply] = await workerOnChannel(context, engine).send({
    kind: CpuTaskKind.Compress,
    operation: "deflate",
    bytes: new Uint8Array([1]),
    memoryToHold: 0,
  });
  assert.ok(reply?.kind === CpuReplyKind.Failed);
  assert.equal(reply.name, "UnreadableMessageError");
  assert.deepEqual(engine.compressedKinds, []);
});

test("a job runs on the engine and comes back with its reply", async (context) => {
  const engine = new CpuEngineDouble();
  const jobs: object[] = [];
  engine.job = (_page, job) => {
    jobs.push(job);
    return Promise.resolve({ kind: JobOutcomeKind.Done, reply: "built" });
  };
  const replies = await workerOnChannel(context, engine).send({ kind: CpuTaskKind.Job, job: JOB, memoryToHold: 0 });
  assert.deepEqual(replies, [
    { kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Done, reply: "built" }, readBytes: 0, heldMemory: 0 },
  ]);
  assert.deepEqual(jobs, [JOB]);
});

test("a job starts once the engine holds the memory the task asks for, and its reply tells the memory held after it", async (context) => {
  const engine = new CpuEngineDouble();
  const heldAtStart: number[] = [];
  engine.job = () => {
    heldAtStart.push(engine.held);
    engine.held = 900;
    return Promise.resolve({ kind: JobOutcomeKind.Done, reply: undefined });
  };
  const replies = await workerOnChannel(context, engine).send({ kind: CpuTaskKind.Job, job: JOB, memoryToHold: 500 });
  assert.deepEqual(
    [heldAtStart, replies],
    [[500], [{ kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Done, reply: undefined }, readBytes: 0, heldMemory: 900 }]],
  );
});

test("a worker whose engine cannot grow to the memory the task asks for refuses the task without running it, and closes", async (context) => {
  const engine = new CpuEngineDouble();
  engine.room = 400;
  const jobs: object[] = [];
  engine.job = (_page, job) => {
    jobs.push(job);
    return Promise.resolve({ kind: JobOutcomeKind.Done, reply: undefined });
  };
  const scope = new WorkerScopeDouble<never>();
  const replies = await workerOnChannel(context, engine, scope).send({ kind: CpuTaskKind.Job, job: JOB, memoryToHold: 500 });
  assert.deepEqual([replies, jobs, scope.closed], [[{ kind: CpuReplyKind.MemoryRefused }], [], true]);
});

test("anything but the ports with the compiled engine sent to the worker makes the worker throw, and the engine is still unloaded", () => {
  const scope = new WorkerScopeDouble<never>();
  const engine = new CpuEngineDouble();
  runCpuWorker(scope, engine);
  assert.throws(() => {
    scope.receive({ kind: CpuTaskKind.Compress });
  }, UnreadableMessageError);
  assert.deepEqual(engine.loadedEngines, []);
});
