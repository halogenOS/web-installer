// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { ChunkOperationKind, JobOutcomeKind, Stage } from "../wasm/contract_constants.ts";
import type { CpuJob, CpuJobOutcome, Progress } from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuTask, type CpuReply, type CpuTask } from "./cpu_messages.ts";
import { CpuPorts } from "./cpu_ports.ts";

const JOB: CpuJob = {
  read_stock_files: {
    walked: undefined,
    work: { built: "vendor", parts: [], partition: "vendor", files: [], copied_before: 0, total: 0 },
  },
};
const DONE: CpuJobOutcome = { kind: JobOutcomeKind.Done, reply: undefined };

class CpuWorkerEnd {
  readonly #port: MessagePort;
  readonly #arrived: CpuTask[] = [];
  readonly #waiting: ((task: CpuTask) => void)[] = [];
  received = 0;

  constructor(port: MessagePort) {
    this.#port = port;
    port.onmessage = (event: MessageEvent<unknown>) => {
      const task = readCpuTask(event.data);
      assert.ok(task !== undefined);
      this.received += 1;
      const waiting = this.#waiting.shift();
      if (waiting === undefined) this.#arrived.push(task);
      else waiting(task);
    };
  }

  next(): Promise<CpuTask> {
    const arrived = this.#arrived.shift();
    if (arrived !== undefined) return Promise.resolve(arrived);
    return new Promise((resolve) => {
      this.#waiting.push(resolve);
    });
  }

  reply(reply: CpuReply): void {
    this.#port.postMessage(reply);
  }

  replyUnreadable(): void {
    this.#port.postMessage({ kind: "riddle" });
  }
}

interface CpuChannels {
  ports: CpuPorts;
  workers: CpuWorkerEnd[];
  reports: Progress[];
}

function cpuChannels(context: TestContext, count: number): CpuChannels {
  const channels = Array.from({ length: count }, () => new MessageChannel());
  context.after(() => {
    for (const channel of channels) {
      channel.port1.close();
      channel.port2.close();
    }
  });
  const reports: Progress[] = [];
  return {
    ports: new CpuPorts(
      channels.map(({ port2 }) => port2),
      (progress) => reports.push(progress),
    ),
    workers: channels.map(({ port1 }) => new CpuWorkerEnd(port1)),
    reports,
  };
}

function compressed(bytes: number[]): CpuReply {
  return { kind: CpuReplyKind.Compressed, bytes: new Uint8Array(bytes) };
}

function bytesOf(task: CpuTask): Uint8Array | undefined {
  return task.kind === CpuTaskKind.Compress ? task.bytes : undefined;
}

test("the ports count one compressor for each port", (context) => {
  assert.equal(cpuChannels(context, 3).ports.count(), 3);
});

test("each worker works on one task at a time, and a task waits for the first worker that is free", async (context) => {
  const { ports, workers } = cpuChannels(context, 2);
  const [first, second] = workers;
  assert.ok(first !== undefined && second !== undefined);
  const results = [1, 2, 3].map((byte) => ports.compress(ChunkOperationKind.ReplaceXz, new Uint8Array([byte])));
  assert.deepEqual(bytesOf(await first.next()), new Uint8Array([1]));
  assert.deepEqual(bytesOf(await second.next()), new Uint8Array([2]));
  first.reply(compressed([10]));
  const third = await first.next();
  assert.deepEqual(third, { kind: CpuTaskKind.Compress, operation: ChunkOperationKind.ReplaceXz, bytes: new Uint8Array([3]) });
  second.reply(compressed([20]));
  first.reply(compressed([30]));
  assert.deepEqual(await Promise.all(results), [new Uint8Array([10]), new Uint8Array([20]), new Uint8Array([30])]);
  assert.deepEqual([first.received, second.received], [2, 1]);
});

test("a chunk moves to its worker without a copy", async (context) => {
  const { ports, workers } = cpuChannels(context, 1);
  const chunk = new Uint8Array([1, 2, 3]);
  const result = ports.compress(ChunkOperationKind.Replace, chunk);
  assert.equal(chunk.byteLength, 0);
  workers[0]?.reply(compressed([1]));
  await result;
});

test("a failed compression rejects its chunk with the name and message sent by the worker, and the next chunk goes on", async (context) => {
  const { ports, workers } = cpuChannels(context, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  const failing = ports.compress(ChunkOperationKind.ReplaceBz, new Uint8Array([1]));
  const next = ports.compress(ChunkOperationKind.ReplaceBz, new Uint8Array([2]));
  await worker.next();
  worker.reply({ kind: CpuReplyKind.Failed, name: "RangeError", message: "The chunk is too large." });
  await assert.rejects(failing, (failure) => failure instanceof Error && failure.name === "RangeError" && failure.message === "The chunk is too large.");
  assert.deepEqual(bytesOf(await worker.next()), new Uint8Array([2]));
  worker.reply(compressed([7]));
  assert.deepEqual(await next, new Uint8Array([7]));
});

test("a job settles with the reply of its worker, and the progress it sent before goes to the report", async (context) => {
  const { ports, workers, reports } = cpuChannels(context, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  const run = ports.run(JOB, new AbortController().signal);
  assert.deepEqual(await worker.next(), { kind: CpuTaskKind.Job, job: JOB });
  const progress: Progress = { stage: Stage.ReadingStockFiles, partition: "vendor", done: 3, total: 6 };
  worker.reply({ kind: CpuReplyKind.Report, progress });
  worker.reply({ kind: CpuReplyKind.JobDone, reply: DONE });
  assert.deepEqual(await run, DONE);
  assert.deepEqual(reports, [progress]);
});

test("a reply that cannot be read rejects the task of its worker, and the next task goes on", async (context) => {
  const { ports, workers } = cpuChannels(context, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  const unanswered = ports.run(JOB, new AbortController().signal);
  const next = ports.compress(ChunkOperationKind.Replace, new Uint8Array([1]));
  await worker.next();
  worker.replyUnreadable();
  await assert.rejects(unanswered, (failure) => failure instanceof Error && failure.name === "UnreadableMessageError");
  await worker.next();
  worker.reply(compressed([1]));
  await next;
});

test("an aborted job that still waits never reaches a worker, and the next task goes on", async (context) => {
  const { ports, workers } = cpuChannels(context, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  const running = ports.compress(ChunkOperationKind.Replace, new Uint8Array([1]));
  const abort = new AbortController();
  const givenUp = ports.run(JOB, abort.signal);
  const next = ports.compress(ChunkOperationKind.Replace, new Uint8Array([2]));
  abort.abort();
  await assert.rejects(givenUp, (failure) => failure instanceof DOMException && failure.name === "AbortError");
  await worker.next();
  worker.reply(compressed([1]));
  await running;
  assert.deepEqual(bytesOf(await worker.next()), new Uint8Array([2]));
  worker.reply(compressed([2]));
  await next;
  assert.equal(worker.received, 2);
});

test("an aborted running job rejects at once, its reports stop, and its worker takes the next task once it answers", async (context) => {
  const { ports, workers, reports } = cpuChannels(context, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  const abort = new AbortController();
  const givenUp = ports.run(JOB, abort.signal);
  const next = ports.compress(ChunkOperationKind.Replace, new Uint8Array([2]));
  await worker.next();
  abort.abort();
  await assert.rejects(givenUp, (failure) => failure instanceof DOMException && failure.name === "AbortError");
  worker.reply({ kind: CpuReplyKind.Report, progress: { stage: Stage.ReadingStockFiles, partition: "vendor", done: 3, total: 6 } });
  worker.reply({ kind: CpuReplyKind.JobDone, reply: DONE });
  assert.deepEqual(bytesOf(await worker.next()), new Uint8Array([2]));
  worker.reply(compressed([2]));
  await next;
  assert.deepEqual(reports, []);
});
