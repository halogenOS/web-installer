// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { JobWorkers, type ChunkOperationKind } from "../wasm/contract_constants.ts";
import type { CpuJob, CpuJobOutcome, Progress } from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuReply, type CpuTask, type CpuWork, type TaskEnd } from "./cpu_messages.ts";
import { ReaderLedger, readerLimit } from "./reader_ledger.ts";
import { errorOf, reportOf } from "./reported_error.ts";

export interface ReaderRecord {
  readonly readersOfLastRun: number | undefined;
  recordReaders(readers: number): void;
}

interface WaitingTask {
  work: CpuWork;
  transfer: Transferable[];
  workers: JobWorkers;
  end: (end: TaskEnd) => void;
  signal: AbortSignal | undefined;
  report: ((progress: Progress) => void) | undefined;
}

interface RunningTask {
  waiting: WaitingTask;
  started: number;
}

const UNREADABLE_REPLY: TaskEnd = {
  kind: CpuReplyKind.Failed,
  name: "UnreadableMessageError",
  message: "A processor worker sent a message that the engine worker cannot read.",
};

function failureOf(end: TaskEnd): Error {
  switch (end.kind) {
    case CpuReplyKind.Failed:
      return errorOf(end);
    case CpuReplyKind.Compressed:
    case CpuReplyKind.JobDone:
      return new Error(`A processor worker ended a task with the reply ${end.kind} of another kind of task.`);
  }
}

export class CpuPorts {
  readonly #ports: MessagePort[];
  readonly #waiting: WaitingTask[] = [];
  readonly #running = new Map<MessagePort, RunningTask>();
  readonly #readers: ReaderLedger<MessagePort>;
  readonly #record: ReaderRecord;
  readonly #clock: () => number;

  constructor(ports: readonly MessagePort[], record: ReaderRecord, clock: () => number) {
    this.#ports = [...ports];
    this.#readers = new ReaderLedger(readerLimit(ports.length, record.readersOfLastRun));
    this.#record = record;
    this.#clock = clock;
    for (const port of ports) {
      port.onmessage = (event: MessageEvent<unknown>) => {
        const reply = readCpuReply(event.data);
        if (reply === undefined) {
          this.#finish(port, UNREADABLE_REPLY);
          return;
        }
        switch (reply.kind) {
          case CpuReplyKind.Report: {
            const waiting = this.#running.get(port)?.waiting;
            if (waiting?.signal?.aborted !== true) waiting?.report?.(reply.progress);
            break;
          }
          case CpuReplyKind.MemoryRefused:
            this.#dropWorkerThatRefusedMemory(port);
            break;
          case CpuReplyKind.Compressed:
          case CpuReplyKind.JobDone:
          case CpuReplyKind.Failed:
            this.#finish(port, reply);
        }
      };
    }
  }

  count(): number {
    return this.#ports.length;
  }

  readersAtOnce(): number {
    return this.#readers.readersAtOnce();
  }

  compress(operation: ChunkOperationKind, bytes: Uint8Array<ArrayBuffer>): Promise<Uint8Array> {
    return new Promise((resolve, reject) => {
      this.#start({
        work: { kind: CpuTaskKind.Compress, operation, bytes },
        transfer: [bytes.buffer],
        workers: JobWorkers.Any,
        end: (end) => {
          if (end.kind === CpuReplyKind.Compressed) resolve(end.bytes);
          else reject(failureOf(end));
        },
        signal: undefined,
        report: undefined,
      });
    });
  }

  // An abort rejects the job at once. A job still waiting never reaches a worker. A running job keeps its worker until
  // the worker answers, and its reports no longer go to `report`.
  run(
    job: CpuJob,
    workers: JobWorkers,
    signal: AbortSignal,
    report: (progress: Progress) => void,
  ): Promise<CpuJobOutcome> {
    return new Promise((resolve, reject) => {
      const giveUp = (): void => {
        this.#dropWaiting(waiting);
        reject(signal.reason);
      };
      const waiting: WaitingTask = {
        work: { kind: CpuTaskKind.Job, job },
        transfer: [],
        workers,
        end: (end) => {
          signal.removeEventListener("abort", giveUp);
          if (end.kind === CpuReplyKind.JobDone) resolve(end.reply);
          else reject(failureOf(end));
        },
        signal,
        report,
      };
      signal.addEventListener("abort", giveUp, { once: true });
      this.#start(waiting);
    });
  }

  #start(waiting: WaitingTask): void {
    this.#waiting.push(waiting);
    this.#handOverWaiting();
  }

  #dropWaiting(waiting: WaitingTask): void {
    const index = this.#waiting.indexOf(waiting);
    if (index !== -1) this.#waiting.splice(index, 1);
  }

  #finish(port: MessagePort, end: TaskEnd): void {
    const running = this.#running.get(port);
    this.#running.delete(port);
    if (running?.waiting.workers === JobWorkers.Readers && end.kind === CpuReplyKind.JobDone) {
      this.#readers.jobEnded(port, {
        packedBytes: end.readBytes,
        started: running.started,
        ended: this.#clock(),
        heldMemory: end.heldMemory,
      });
    }
    running?.waiting.end(end);
    this.#handOverWaiting();
  }

  #dropWorkerThatRefusedMemory(port: MessagePort): void {
    const running = this.#running.get(port);
    this.#running.delete(port);
    this.#ports.splice(this.#ports.indexOf(port), 1);
    port.onmessage = null;
    port.close();
    this.#readers.growFailed(port);
    if (running !== undefined && running.waiting.signal?.aborted !== true) {
      if (this.#recordReaders(this.#readers.readers(), running.waiting)) this.#waiting.unshift(running.waiting);
    }
    this.#handOverWaiting();
  }

  #recordReaders(readers: number, waiting: WaitingTask): boolean {
    try {
      this.#record.recordReaders(readers);
      return true;
    } catch (cause) {
      if (!(cause instanceof DOMException)) throw cause;
      waiting.end({ kind: CpuReplyKind.Failed, ...reportOf(cause) });
      return false;
    }
  }

  #handOverWaiting(): void {
    for (const waiting of [...this.#waiting]) {
      const port = this.#freePortFor(waiting.workers);
      if (port !== undefined) this.#handOver(port, waiting);
    }
  }

  #freePortFor(workers: JobWorkers): MessagePort | undefined {
    const free = this.#ports.filter((port) => !this.#running.has(port));
    const others = free.filter((port) => !this.#readers.isReader(port));
    switch (workers) {
      case JobWorkers.Readers:
        return free.find((port) => this.#readers.isReader(port)) ?? (this.#readers.mayAdd() ? others[0] : undefined);
      case JobWorkers.Any:
        return others[0] ?? free[0];
    }
  }

  #handOver(port: MessagePort, waiting: WaitingTask): void {
    this.#dropWaiting(waiting);
    const started = this.#clock();
    let memoryToHold = 0;
    if (waiting.workers === JobWorkers.Readers && !this.#readers.isReader(port)) {
      if (!this.#recordReaders(this.#readers.readers() + 1, waiting)) return;
      this.#readers.add(port, started);
      memoryToHold = this.#readers.largestReaderMemory();
    }
    this.#running.set(port, { waiting, started });
    const task: CpuTask = { ...waiting.work, memoryToHold };
    port.postMessage(task, waiting.transfer);
  }
}
