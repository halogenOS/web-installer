// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import type { TestContext } from "node:test";
import { PageMessageKind, readPageMessage, type PageMessage, type WorkerMessage } from "../engine/messages.ts";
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

  receive(data: object): void {
    deliverMessage(this, data);
  }

  close(): void {
    this.closed = true;
  }
}

export type WorkerInput = PageMessage | MessagePort;

export class WorkerDouble implements MessageTarget<object> {
  readonly received: WorkerInput[] = [];
  onmessage: ((event: MessageEvent<object>) => void) | null = null;
  onerror: ((event: { message: string }) => void) | null = null;
  readonly #waitingForFirst: ((input: WorkerInput) => void)[] = [];

  postMessage(message: unknown): void {
    const input = message instanceof MessagePort ? message : readPageMessage(message);
    assert.ok(input !== undefined, "The page sent a message that neither worker can read.");
    this.received.push(input);
    for (const resolve of this.#waitingForFirst.splice(0)) resolve(input);
  }

  firstReceived(): Promise<WorkerInput> {
    const [first] = this.received;
    if (first !== undefined) return Promise.resolve(first);
    return failWhenIdle(
      new Promise((resolve) => {
        this.#waitingForFirst.push(resolve);
      }),
    );
  }

  get stopped(): boolean {
    return this.received.some((input) => !(input instanceof MessagePort) && input.kind === PageMessageKind.Stop);
  }

  sendToPage(message: WorkerMessage): void {
    deliverMessage(this, message);
  }

  sendUnreadableToPage(data: object): void {
    deliverMessage(this, data);
  }

  fail(message: string): void {
    this.onerror?.({ message });
  }
}

function runPorts(message: PageMessage): MessagePort[] {
  switch (message.kind) {
    case PageMessageKind.Install:
    case PageMessageKind.SavePackage:
      return message.cpuPorts;
    case PageMessageKind.PhoneChosen:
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
}

export function provideWorkers(context: TestContext): StartedWorkers {
  const all: WorkerDouble[] = [];
  provideGlobal(
    context,
    globalThis,
    "Worker",
    class extends WorkerDouble {
      constructor() {
        super();
        all.push(this);
      }
    },
  );
  const isEngine = (worker: WorkerDouble): boolean => !(worker.received[0] instanceof MessagePort);
  context.after(() => {
    for (const worker of all) {
      for (const input of worker.received) {
        const ports = input instanceof MessagePort ? [input] : runPorts(input);
        for (const port of ports) port.close();
      }
    }
  });
  return {
    all,
    engines: () => all.filter(isEngine),
    engine: () => {
      const engines = all.filter(isEngine);
      assert.equal(engines.length, 1);
      const [engine] = engines;
      assert.ok(engine !== undefined);
      return engine;
    },
    cpu: () => all.filter((worker) => !isEngine(worker)),
  };
}
