// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { ChunkOperationKind } from "../wasm/contract_constants.ts";
import type { CpuJob, CpuJobOutcome, Progress } from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuReply, type CpuTask, type TaskEnd } from "./cpu_messages.ts";
import { errorOf } from "./reported_error.ts";

interface WaitingTask {
  task: CpuTask;
  transfer: Transferable[];
  end: (end: TaskEnd) => void;
  signal: AbortSignal | undefined;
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
  readonly #ports: readonly MessagePort[];
  readonly #waiting: WaitingTask[] = [];
  readonly #running = new Map<MessagePort, WaitingTask>();

  constructor(ports: readonly MessagePort[], report: (progress: Progress) => void) {
    this.#ports = ports;
    for (const port of ports) {
      port.onmessage = (event: MessageEvent<unknown>) => {
        const reply = readCpuReply(event.data);
        if (reply === undefined) {
          this.#finish(port, UNREADABLE_REPLY);
          return;
        }
        switch (reply.kind) {
          case CpuReplyKind.Report:
            if (this.#running.get(port)?.signal?.aborted !== true) report(reply.progress);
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

  compress(operation: ChunkOperationKind, bytes: Uint8Array<ArrayBuffer>): Promise<Uint8Array> {
    return new Promise((resolve, reject) => {
      this.#start({
        task: { kind: CpuTaskKind.Compress, operation, bytes },
        transfer: [bytes.buffer],
        end: (end) => {
          if (end.kind === CpuReplyKind.Compressed) resolve(end.bytes);
          else reject(failureOf(end));
        },
        signal: undefined,
      });
    });
  }

  // An abort rejects the job at once. A job still waiting never reaches a worker. A running job keeps its worker until
  // the worker answers, and its reports no longer go to the report.
  run(job: CpuJob, signal: AbortSignal): Promise<CpuJobOutcome> {
    return new Promise((resolve, reject) => {
      const giveUp = (): void => {
        this.#dropWaiting(waiting);
        reject(signal.reason);
      };
      const waiting: WaitingTask = {
        task: { kind: CpuTaskKind.Job, job },
        transfer: [],
        end: (end) => {
          signal.removeEventListener("abort", giveUp);
          if (end.kind === CpuReplyKind.JobDone) resolve(end.reply);
          else reject(failureOf(end));
        },
        signal,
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
    running?.end(end);
    this.#handOverWaiting();
  }

  #handOverWaiting(): void {
    for (const port of this.#ports) {
      if (this.#running.has(port)) continue;
      const waiting = this.#waiting.shift();
      if (waiting === undefined) return;
      this.#running.set(port, waiting);
      port.postMessage(waiting.task, waiting.transfer);
    }
  }
}
