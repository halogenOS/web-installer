// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { ChunkOperationKind, JobOutcomeKind, JobWorkers, Stage } from "../wasm/contract_constants.ts";
import type { CpuJob, CpuJobOutcome, Progress } from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuTask, type CpuReply, type CpuTask } from "./cpu_messages.ts";
import { BrowserFileSystemError } from "../browser_doubles/origin_private_files.ts";
import { BrowserWebIdlError, isBrowserWebIdlError } from "../browser_doubles/web_idl_error.ts";
import { ReaderRecordDouble } from "../engine_doubles/reader_record_double.ts";
import { CpuPorts } from "./cpu_ports.ts";

const JOB: CpuJob = {
  read_stock_files: {
    walked: undefined,
    work: { built: "vendor", parts: [], partition: "vendor", files: [] },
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
  report: (progress: Progress) => void;
  record: ReaderRecordDouble;
  clock: { now: number };
}

function cpuChannels(context: TestContext, count: number, readersOfLastRun?: number): CpuChannels {
  const channels = Array.from({ length: count }, () => new MessageChannel());
  context.after(() => {
    for (const channel of channels) {
      channel.port1.close();
      channel.port2.close();
    }
  });
  const reports: Progress[] = [];
  const record = new ReaderRecordDouble(readersOfLastRun);
  const clock = { now: 0 };
  return {
    ports: new CpuPorts(
      channels.map(({ port2 }) => port2),
      record,
      () => clock.now,
    ),
    workers: channels.map(({ port1 }) => new CpuWorkerEnd(port1)),
    reports,
    report: (progress) => reports.push(progress),
    record,
    clock,
  };
}

function jobDone(readBytes: number): CpuReply {
  return { kind: CpuReplyKind.JobDone, reply: DONE, readBytes, heldMemory: 0 };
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

test("the ports run one reader job at once before the first reader joins", (context) => {
  assert.equal(cpuChannels(context, 3).ports.readersAtOnce(), 1);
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
  assert.deepEqual(third, {
    kind: CpuTaskKind.Compress,
    operation: ChunkOperationKind.ReplaceXz,
    bytes: new Uint8Array([3]),
    memoryToHold: 0,
  });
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
  worker.reply({ kind: CpuReplyKind.Failed, name: RangeError.name, message: "The chunk is too large." });
  await assert.rejects(failing, (failure) => failure instanceof Error && failure.name === RangeError.name && failure.message === "The chunk is too large.");
  assert.deepEqual(bytesOf(await worker.next()), new Uint8Array([2]));
  worker.reply(compressed([7]));
  assert.deepEqual(await next, new Uint8Array([7]));
});

test("a job settles with the reply of its worker, and the progress it sent before goes to its report", async (context) => {
  const { ports, workers, reports, report } = cpuChannels(context, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  const run = ports.run(JOB, JobWorkers.Any, new AbortController().signal, report);
  assert.deepEqual(await worker.next(), { kind: CpuTaskKind.Job, job: JOB, memoryToHold: 0 });
  const progress: Progress = { stage: Stage.ReadingStockFiles, partition: "vendor", done: 3, total: 6 };
  worker.reply({ kind: CpuReplyKind.Report, progress });
  worker.reply(jobDone(0));
  assert.deepEqual(await run, DONE);
  assert.deepEqual(reports, [progress]);
});

test("the progress of each running job goes to the report given with it", async (context) => {
  const { ports, workers } = cpuChannels(context, 2);
  const [first, second] = workers;
  assert.ok(first !== undefined && second !== undefined);
  const reports: Progress[][] = [[], []];
  const runs = reports.map((sent) =>
    ports.run(JOB, JobWorkers.Any, new AbortController().signal, (progress) => sent.push(progress)),
  );
  await Promise.all([first.next(), second.next()]);
  const progress = (done: number): Progress => ({ stage: Stage.ReadingStockFiles, partition: "vendor", done, total: 6 });
  second.reply({ kind: CpuReplyKind.Report, progress: progress(2) });
  first.reply({ kind: CpuReplyKind.Report, progress: progress(1) });
  first.reply(jobDone(0));
  second.reply(jobDone(0));
  await Promise.all(runs);
  assert.deepEqual(reports, [[progress(1)], [progress(2)]]);
});

test("a reply that cannot be read rejects the task of its worker, and the next task goes on", async (context) => {
  const { ports, workers } = cpuChannels(context, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  const unanswered = ports.run(JOB, JobWorkers.Any, new AbortController().signal, unexpectedReport);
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
  const givenUp = ports.run(JOB, JobWorkers.Any, abort.signal, unexpectedReport);
  const next = ports.compress(ChunkOperationKind.Replace, new Uint8Array([2]));
  abort.abort();
  await assert.rejects(givenUp, (failure) => isBrowserWebIdlError(failure, BrowserWebIdlError.Abort));
  await worker.next();
  worker.reply(compressed([1]));
  await running;
  assert.deepEqual(bytesOf(await worker.next()), new Uint8Array([2]));
  worker.reply(compressed([2]));
  await next;
  assert.equal(worker.received, 2);
});

test("an aborted running job rejects at once, its reports stop, and its worker takes the next task once it answers", async (context) => {
  const { ports, workers, reports, report } = cpuChannels(context, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  const abort = new AbortController();
  const givenUp = ports.run(JOB, JobWorkers.Any, abort.signal, report);
  const next = ports.compress(ChunkOperationKind.Replace, new Uint8Array([2]));
  await worker.next();
  abort.abort();
  await assert.rejects(givenUp, (failure) => isBrowserWebIdlError(failure, BrowserWebIdlError.Abort));
  worker.reply({ kind: CpuReplyKind.Report, progress: { stage: Stage.ReadingStockFiles, partition: "vendor", done: 3, total: 6 } });
  worker.reply(jobDone(0));
  assert.deepEqual(bytesOf(await worker.next()), new Uint8Array([2]));
  worker.reply(compressed([2]));
  await next;
  assert.deepEqual(reports, []);
});

function unexpectedReport(progress: Progress): void {
  assert.fail(`A job of this test reported ${progress.stage}.`);
}

function readerJob(ports: CpuPorts): Promise<CpuJobOutcome> {
  return ports.run(JOB, JobWorkers.Readers, new AbortController().signal, unexpectedReport);
}

test("a reader job makes a free worker a reader once the record lists it, and the next reader job goes to that reader", async (context) => {
  const { ports, workers, record } = cpuChannels(context, 2);
  const [first, second] = workers;
  assert.ok(first !== undefined && second !== undefined);
  const read = readerJob(ports);
  await first.next();
  assert.deepEqual(record.recorded, [1]);
  first.reply(jobDone(100));
  await read;
  const compressing = ports.compress(ChunkOperationKind.Replace, new Uint8Array([1]));
  const again = readerJob(ports);
  assert.equal((await second.next()).kind, CpuTaskKind.Compress);
  assert.equal((await first.next()).kind, CpuTaskKind.Job);
  second.reply(compressed([1]));
  first.reply(jobDone(100));
  await Promise.all([compressing, again]);
  assert.deepEqual([first.received, second.received, record.recorded], [2, 1, [1]]);
});

test("a reader joins once the newest one raised the packed bytes per second, and none after one that did not", async (context) => {
  const { ports, workers, record, clock } = cpuChannels(context, 3);
  const [first, second, third] = workers;
  assert.ok(first !== undefined && second !== undefined && third !== undefined);
  const reads = [readerJob(ports), readerJob(ports)];
  await first.next();
  clock.now = 10;
  first.reply(jobDone(100));
  await first.next();
  assert.equal(second.received, 0);
  clock.now = 20;
  first.reply(jobDone(100));
  reads.push(readerJob(ports), readerJob(ports));
  await first.next();
  await second.next();
  clock.now = 30;
  second.reply(jobDone(10));
  first.reply(jobDone(10));
  reads.push(readerJob(ports), readerJob(ports), readerJob(ports));
  await first.next();
  await second.next();
  first.reply(jobDone(10));
  await first.next();
  first.reply(jobDone(10));
  second.reply(jobDone(10));
  await Promise.all(reads);
  assert.deepEqual([first.received, second.received, third.received, record.recorded], [5, 2, 0, [1, 2]]);
});

test("a run after one whose tab died with two readers reads with one", async (context) => {
  const { ports, workers, record } = cpuChannels(context, 2, 2);
  const [first, second] = workers;
  assert.ok(first !== undefined && second !== undefined);
  const reads = [readerJob(ports), readerJob(ports)];
  await first.next();
  first.reply(jobDone(100));
  await first.next();
  first.reply(jobDone(100));
  await Promise.all(reads);
  assert.deepEqual([second.received, record.recorded], [0, [1]]);
});

test("a reader job whose reader cannot be recorded fails with the refusal, and the worker stays without a decoder", async (context) => {
  const { ports, workers, record } = cpuChannels(context, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  record.refusal = new DOMException("The storage is full.", BrowserFileSystemError.QuotaExceeded);
  await assert.rejects(readerJob(ports), (failure) => failure instanceof Error && failure.name === BrowserFileSystemError.QuotaExceeded);
  record.refusal = undefined;
  const read = readerJob(ports);
  await worker.next();
  worker.reply(jobDone(1));
  await read;
  assert.deepEqual([worker.received, record.recorded], [1, [1]]);
});

function memoryToHoldOf(task: CpuTask): number {
  return task.memoryToHold;
}

test("a worker that joins the readers first grows to the most memory that a reader held after a job", async (context) => {
  const { ports, workers, clock } = cpuChannels(context, 2);
  const [first, second] = workers;
  assert.ok(first !== undefined && second !== undefined);
  const read = readerJob(ports);
  assert.equal(memoryToHoldOf(await first.next()), 0);
  clock.now = 10;
  first.reply({ kind: CpuReplyKind.JobDone, reply: DONE, readBytes: 100, heldMemory: 500 });
  await read;
  const reads = [readerJob(ports), readerJob(ports)];
  assert.deepEqual([memoryToHoldOf(await first.next()), memoryToHoldOf(await second.next())], [0, 500]);
  first.reply(jobDone(100));
  second.reply(jobDone(100));
  await Promise.all(reads);
});

test("a worker that cannot grow to the memory of the readers leaves, its job goes to a reader, and no more readers join", async (context) => {
  const { ports, workers, record, clock } = cpuChannels(context, 3);
  const [first, second, third] = workers;
  assert.ok(first !== undefined && second !== undefined && third !== undefined);
  const read = readerJob(ports);
  await first.next();
  clock.now = 10;
  first.reply({ kind: CpuReplyKind.JobDone, reply: DONE, readBytes: 100, heldMemory: 500 });
  await read;
  assert.equal(ports.readersAtOnce(), 2);
  const reads = [readerJob(ports), readerJob(ports)];
  await first.next();
  await second.next();
  second.reply({ kind: CpuReplyKind.MemoryRefused });
  first.reply(jobDone(100));
  await first.next();
  first.reply(jobDone(100));
  await Promise.all(reads);
  assert.deepEqual(
    [first.received, second.received, third.received, ports.count(), record.recorded, ports.readersAtOnce()],
    [3, 1, 0, 2, [1, 2, 1], 1],
  );
});
