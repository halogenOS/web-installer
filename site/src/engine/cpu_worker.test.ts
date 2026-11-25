// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { failWhenIdle } from "../browser_doubles/event_loop.ts";
import { ROOMY_QUOTA, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { WorkerScopeDouble } from "../browser_doubles/web_workers.ts";
import { CpuEngineDouble, cpuWorkerPort } from "../engine_doubles/cpu_worker_double.ts";
import { InstallStore } from "../store/install_store.ts";
import { ChunkOperationKind, Stage } from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuReply, type CpuReply } from "./cpu_messages.ts";
import { runCpuWorker } from "./cpu_worker.ts";
import { UnreadableMessageError } from "./messages.ts";

const JOB = { build_image: { partition: "vendor" } };
const ENDS: readonly CpuReply["kind"][] = [
  CpuReplyKind.Compressed,
  CpuReplyKind.JobDone,
  CpuReplyKind.JobRefused,
  CpuReplyKind.Failed,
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

function workerOnChannel(context: TestContext, engine: CpuEngineDouble): EngineWorkerEnd {
  return new EngineWorkerEnd(cpuWorkerPort(context, engine));
}

function compress(operation: ChunkOperationKind, bytes: number[]): object {
  return { kind: CpuTaskKind.Compress, operation, bytes: new Uint8Array(bytes) };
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
      [{ kind: CpuReplyKind.Failed, name: "RangeError", message: "The chunk is larger than a block." }],
      [{ kind: CpuReplyKind.Failed, name: "Error", message: "The encoder ran out of memory." }],
    ],
  );
});

test("a task that the worker cannot read comes back failed, and the engine works on nothing", async (context) => {
  const engine = new CpuEngineDouble();
  const [reply] = await workerOnChannel(context, engine).send({
    kind: CpuTaskKind.Compress,
    operation: "deflate",
    bytes: new Uint8Array([1]),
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
    return Promise.resolve({ reply: "built" });
  };
  const replies = await workerOnChannel(context, engine).send({ kind: CpuTaskKind.Job, job: JOB });
  assert.deepEqual(replies, [{ kind: CpuReplyKind.JobDone, reply: { reply: "built" } }]);
  assert.deepEqual(jobs, [JOB]);
});

test("a job that the engine fails comes back with its failure", async (context) => {
  const engine = new CpuEngineDouble();
  const failure = { cause: "The stock image is not in the archive.", next_step: "ReportText" };
  engine.job = () => Promise.reject(failure);
  const replies = await workerOnChannel(context, engine).send({ kind: CpuTaskKind.Job, job: JOB });
  assert.deepEqual(replies, [{ kind: CpuReplyKind.JobRefused, failure }]);
});

test("each piece that a job writes is in the stored file once its write returns, and the progress comes before the reply", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const store = new InstallStore();
  await store.createShared("vendor.img", 8);
  const stored = store.file("vendor.img");
  const progress = { stage: Stage.Building, partition: "vendor", done: 3, total: 8 } as const;
  const engine = new CpuEngineDouble();
  engine.job = async (page) => {
    const sink = await page.fileFrom("vendor.img", 4);
    const taken = sink.write(new Uint8Array([1, 2]));
    const storedAfterFirst = [...stored.read(4, 2)];
    sink.write(new Uint8Array([3]));
    page.report(progress);
    sink.flush();
    return { reply: [taken, ...storedAfterFirst] };
  };
  const replies = await workerOnChannel(context, engine).send({ kind: CpuTaskKind.Job, job: JOB });
  assert.deepEqual(replies, [
    { kind: CpuReplyKind.Report, progress },
    { kind: CpuReplyKind.JobDone, reply: { reply: [2, 1, 2] } },
  ]);
  assert.deepEqual(stored.read(0, 8), new Uint8Array([0, 0, 0, 0, 1, 2, 3, 0]));
  await store.remove("vendor.img");
});

test("a job cannot write into a stored file while the engine worker alone has it open", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const store = new InstallStore();
  await store.create("vendor.img", 2);
  const engine = new CpuEngineDouble();
  engine.job = async (page) => {
    await page.fileFrom("vendor.img", 0);
    return { reply: null };
  };
  const [reply] = await workerOnChannel(context, engine).send({ kind: CpuTaskKind.Job, job: JOB });
  assert.ok(reply?.kind === CpuReplyKind.Failed);
  assert.equal(reply.name, "NoModificationAllowedError");
  assert.deepEqual(store.file("vendor.img").read(0, 2), new Uint8Array([0, 0]));
});

test("a job reads the ranges of a shared stored file that the engine worker goes on filling, and closes it at its end", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const store = new InstallStore();
  await store.createShared("stock-0-part-0.7z", 4);
  const stored = store.file("stock-0-part-0.7z");
  stored.writeAt(0, new Uint8Array([1, 2]));
  const engine = new CpuEngineDouble();
  engine.job = async (page) => {
    const part = await page.sharedFile("stock-0-part-0.7z");
    const first = [...part.read(0, 2)];
    stored.writeAt(2, new Uint8Array([3, 4]));
    return { reply: [...first, ...part.read(2, 2)] };
  };
  const replies = await workerOnChannel(context, engine).send({ kind: CpuTaskKind.Job, job: JOB });
  assert.deepEqual(replies, [{ kind: CpuReplyKind.JobDone, reply: { reply: [1, 2, 3, 4] } }]);
  await store.remove("stock-0-part-0.7z");
});

test("anything but a port sent to the worker makes the worker throw, and the engine is still unloaded", () => {
  const scope = new WorkerScopeDouble<never>();
  const engine = new CpuEngineDouble();
  runCpuWorker(scope, engine);
  assert.throws(() => {
    scope.receive({ kind: CpuTaskKind.Compress });
  }, UnreadableMessageError);
  assert.equal(engine.loads, 0);
});
