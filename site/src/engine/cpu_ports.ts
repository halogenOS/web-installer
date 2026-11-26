// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { ChunkOperationKind } from "../wasm/contract_constants.ts";
import type { CpuJob, CpuJobOutcome, Progress } from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuReply, type CpuTask, type TaskEnd } from "./cpu_messages.ts";

interface WaitingTask {
  task: CpuTask;
  transfer: Transferable[];
  end: (end: TaskEnd) => void;
}

const UNREADABLE_REPLY: TaskEnd = {
  kind: CpuReplyKind.Failed,
  name: "UnreadableMessageError",
  message: "A processor worker sent a message that the engine worker cannot read.",
};

function failureOf(end: TaskEnd): Error {
  switch (end.kind) {
    case CpuReplyKind.Failed: {
      const failure = new Error(end.message);
      failure.name = end.name;
      return failure;
    }
    case CpuReplyKind.Compressed:
    case CpuReplyKind.JobDone:
      return new Error(`A processor worker ended a task with the reply ${end.kind} of another kind of task.`);
  }
}

export class CpuPorts {
  readonly #ports: readonly MessagePort[];
  readonly #waiting: WaitingTask[] = [];
  readonly #running = new Map<MessagePort, (end: TaskEnd) => void>();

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
            report(reply.progress);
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
      this.#start({ kind: CpuTaskKind.Compress, operation, bytes }, [bytes.buffer], (end) => {
        if (end.kind === CpuReplyKind.Compressed) resolve(end.bytes);
        else reject(failureOf(end));
      });
    });
  }

  run(job: CpuJob): Promise<CpuJobOutcome> {
    return new Promise((resolve, reject) => {
      this.#start({ kind: CpuTaskKind.Job, job }, [], (end) => {
        if (end.kind === CpuReplyKind.JobDone) resolve(end.reply);
        else reject(failureOf(end));
      });
    });
  }

  #start(task: CpuTask, transfer: Transferable[], end: (end: TaskEnd) => void): void {
    this.#waiting.push({ task, transfer, end });
    this.#handOverWaiting();
  }

  #finish(port: MessagePort, end: TaskEnd): void {
    const running = this.#running.get(port);
    this.#running.delete(port);
    running?.(end);
    this.#handOverWaiting();
  }

  #handOverWaiting(): void {
    for (const port of this.#ports) {
      if (this.#running.has(port)) continue;
      const waiting = this.#waiting.shift();
      if (waiting === undefined) return;
      this.#running.set(port, waiting.end);
      port.postMessage(waiting.task, waiting.transfer);
    }
  }
}
