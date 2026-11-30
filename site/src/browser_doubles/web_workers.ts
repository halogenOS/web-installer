// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import type { TestContext } from "node:test";
import { readCpuWorkerStart, type CpuWorkerStart } from "../engine/cpu_worker.ts";
import { PageMessageKind, readPageMessage, type PageMessage, type WorkerMessage } from "../engine/messages.ts";
import {
  StoredFileWorkerMessageKind,
  readStoredFileWorkerMessage,
  type StoredFileWorkerMessage,
} from "../store/stored_file_worker.ts";
import { failWhenIdle } from "./event_loop.ts";
import { provideGlobal } from "./globals.ts";

interface MessageTarget<T> {
  onmessage: ((event: MessageEvent<T>) => void) | null;
}

function deliverMessage<T>(target: MessageTarget<T>, data: T): void {
  target.onmessage?.(new MessageEvent("message", { data }));
}

// The global scope inside a worker. Messages from the page arrive at `onmessage`, and what the worker posts waits for
// the test in order.
export class WorkerScopeDouble<Posted> implements MessageTarget<unknown> {
  onmessage: ((event: MessageEvent<unknown>) => void) | null = null;
  closed = false;
  readonly #posted: Posted[] = [];
  readonly #waiting: ((message: Posted) => void)[] = [];

  postMessage(message: Posted): void {
    const waiting = this.#waiting.shift();
    if (waiting === undefined) this.#posted.push(message);
    else waiting(message);
  }

  nextPosted(): Promise<Posted> {
    const posted = this.#posted.shift();
    if (posted !== undefined) return Promise.resolve(posted);
    return failWhenIdle(
      new Promise((resolve) => {
        this.#waiting.push(resolve);
      }),
    );
  }

  unread(): Posted[] {
    return [...this.#posted];
  }

  receive(data: unknown): void {
    deliverMessage(this, data);
  }

  close(): void {
    this.closed = true;
  }
}

export const WorkerRole = {
  Engine: "engine",
  Processor: "processor",
  StoredFiles: "stored_files",
} as const;
type WorkerRole = (typeof WorkerRole)[keyof typeof WorkerRole];

const ROLE_OF_SCRIPT = new Map<string, WorkerRole>([
  ["engine_worker_main.ts", WorkerRole.Engine],
  ["cpu_worker_main.ts", WorkerRole.Processor],
  ["stored_file_worker_main.ts", WorkerRole.StoredFiles],
]);

function roleOf(script: URL): WorkerRole {
  const role = ROLE_OF_SCRIPT.get(script.pathname.split("/").at(-1) ?? "");
  assert.ok(role !== undefined, `The page started a worker of an unknown script, ${script.href}.`);
  return role;
}

function readable<T>(read: T | undefined, role: WorkerRole): T {
  assert.ok(read !== undefined, `The page sent a message that the ${role} worker cannot read.`);
  return read;
}

// Node has no ErrorEvent, the event that a worker fires for an error thrown by its script.
class ErrorEventDouble extends Event {
  readonly message: string;

  constructor(type: string, init: { message: string }) {
    super(type);
    this.message = init.message;
  }
}

// A worker runs its handler property as one of the listeners of each event that it fires.
export class WorkerDouble extends EventTarget implements MessageTarget<object> {
  readonly role: WorkerRole;
  readonly pageMessages: PageMessage[] = [];
  readonly cpuStarts: CpuWorkerStart[] = [];
  readonly storedFileMessages: StoredFileWorkerMessage[] = [];
  onmessage: ((event: MessageEvent<object>) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  terminated = false;
  readonly #waitingForFirst: ((message: PageMessage) => void)[] = [];

  constructor(script: URL) {
    super();
    this.role = roleOf(script);
  }

  postMessage(message: unknown): void {
    switch (this.role) {
      case WorkerRole.Engine: {
        const read = readable(readPageMessage(message), this.role);
        this.pageMessages.push(read);
        for (const resolve of this.#waitingForFirst.splice(0)) resolve(read);
        break;
      }
      case WorkerRole.Processor:
        this.cpuStarts.push(readable(readCpuWorkerStart(message), this.role));
        break;
      case WorkerRole.StoredFiles:
        this.storedFileMessages.push(readable(readStoredFileWorkerMessage(message), this.role));
        break;
    }
  }

  firstPageMessage(): Promise<PageMessage> {
    const [first] = this.pageMessages;
    if (first !== undefined) return Promise.resolve(first);
    return failWhenIdle(
      new Promise((resolve) => {
        this.#waitingForFirst.push(resolve);
      }),
    );
  }

  terminate(): void {
    this.terminated = true;
  }

  get stopped(): boolean {
    return (
      this.pageMessages.some((message) => message.kind === PageMessageKind.Stop) ||
      this.storedFileMessages.some((message) => message.kind === StoredFileWorkerMessageKind.Stop)
    );
  }

  get ended(): boolean {
    return this.stopped || this.terminated;
  }

  sendToPage(message: WorkerMessage): void {
    this.#fireMessage(message);
  }

  sendUnreadableToPage(data: object): void {
    this.#fireMessage(data);
  }

  fail(message: string): void {
    this.#fireError(new ErrorEventDouble("error", { message }));
  }

  failToStart(): void {
    this.#fireError(new Event("error"));
  }

  #fireMessage(data: object): void {
    const event = new MessageEvent("message", { data });
    this.onmessage?.(event);
    this.dispatchEvent(event);
  }

  #fireError(event: Event): void {
    this.onerror?.(event);
    this.dispatchEvent(event);
  }

  openPorts(): MessagePort[] {
    return [
      ...this.pageMessages.flatMap(runPorts),
      ...this.cpuStarts.flatMap(({ tasks, storedFiles }) => [tasks, storedFiles]),
      ...this.storedFileMessages.flatMap((message) =>
        message.kind === StoredFileWorkerMessageKind.Serve ? message.ports : [],
      ),
    ];
  }
}

function runPorts(message: PageMessage): MessagePort[] {
  switch (message.kind) {
    case PageMessageKind.Install:
    case PageMessageKind.SavePackage:
    case PageMessageKind.Sideload:
    case PageMessageKind.SideloadSavedPackage:
      return [...message.cpuPorts, message.storedFiles];
    case PageMessageKind.PhoneChosen:
    case PageMessageKind.PhoneNotBack:
    case PageMessageKind.FilesPicked:
    case PageMessageKind.Stop:
      return [];
  }
}

export interface StartedWorkers {
  all: WorkerDouble[];
  engine: () => WorkerDouble;
  engines: () => WorkerDouble[];
  cpu: () => WorkerDouble[];
  storedFiles: () => WorkerDouble;
}

function only(workers: WorkerDouble[]): WorkerDouble {
  assert.equal(workers.length, 1);
  const [worker] = workers;
  assert.ok(worker !== undefined);
  return worker;
}

export function provideWorkers(
  context: TestContext,
  workerDoubleClass: typeof WorkerDouble = WorkerDouble,
): StartedWorkers {
  const all: WorkerDouble[] = [];
  provideGlobal(context, globalThis, "ErrorEvent", ErrorEventDouble);
  provideGlobal(
    context,
    globalThis,
    "Worker",
    class extends workerDoubleClass {
      constructor(script: URL) {
        super(script);
        all.push(this);
      }
    },
  );
  context.after(() => {
    for (const port of all.flatMap((worker) => worker.openPorts())) port.close();
  });
  const ofRole = (role: WorkerRole): WorkerDouble[] => all.filter((worker) => worker.role === role);
  return {
    all,
    engines: () => ofRole(WorkerRole.Engine),
    engine: () => only(ofRole(WorkerRole.Engine)),
    cpu: () => ofRole(WorkerRole.Processor),
    storedFiles: () => only(ofRole(WorkerRole.StoredFiles)),
  };
}
