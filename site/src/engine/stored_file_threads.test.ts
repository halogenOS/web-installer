// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { MessagePort as ThreadPort, Worker } from "node:worker_threads";
import { failWhenIdle } from "../browser_doubles/event_loop.ts";
import { ROOMY_QUOTA, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { COMPILED_ENGINE } from "../engine_doubles/compiled_engine.ts";
import type { StoredFileCopy } from "../engine_doubles/cpu_worker_thread.ts";
import { InstallStore } from "../store/install_store.ts";
import type { StoredFilePort } from "../store/stored_file_exchange.ts";
import { answerStoredFilesOn } from "../store/stored_file_owner.ts";
import { CpuReplyKind, CpuTaskKind, readCpuReply, type CpuReply } from "./cpu_messages.ts";
import { CpuJobKind, JobOutcomeKind, Stage } from "../wasm/contract_constants.ts";
import type { CpuWorkerStart } from "./cpu_worker.ts";

function answerOneTurnLate(port: MessagePort, store: InstallStore): void {
  const late: StoredFilePort = {
    onmessage: null,
    postMessage: (message) => {
      port.postMessage(message);
    },
  };
  port.onmessage = (event: MessageEvent<unknown>) => {
    setImmediate(() => {
      late.onmessage?.(event);
    });
  };
  answerStoredFilesOn(late, store);
}

function threadPort(port: MessagePort): ThreadPort {
  assert.ok(port instanceof ThreadPort);
  return port;
}

function processorOnThread(context: TestContext, store: InstallStore): MessagePort {
  const thread = new Worker(new URL("../engine_doubles/cpu_worker_thread.ts", import.meta.url));
  const tasks = new MessageChannel();
  const storedFiles = new MessageChannel();
  context.after(async () => {
    for (const port of [tasks.port2, storedFiles.port2]) port.close();
    await thread.terminate();
  });
  answerOneTurnLate(storedFiles.port2, store);
  const start: CpuWorkerStart = { tasks: tasks.port1, storedFiles: storedFiles.port1, engine: COMPILED_ENGINE };
  thread.postMessage(start, [threadPort(tasks.port1), threadPort(storedFiles.port1)]);
  return tasks.port2;
}

function runCopy(tasks: MessagePort, job: StoredFileCopy): Promise<(CpuReply | undefined)[]> {
  const replies: (CpuReply | undefined)[] = [];
  const replied = new Promise<(CpuReply | undefined)[]>((resolve) => {
    tasks.onmessage = (event: MessageEvent<unknown>) => {
      const reply = readCpuReply(event.data);
      replies.push(reply);
      if (reply?.kind !== CpuReplyKind.Report) resolve(replies);
    };
  });
  tasks.postMessage({ kind: CpuTaskKind.Job, job: { [CpuJobKind.BuildImage]: job }, memoryToHold: 0 });
  return failWhenIdle(replied);
}

function building(partition: string, total: number): CpuReply {
  return { kind: CpuReplyKind.Report, progress: { stage: Stage.Building, partition, done: total, total } };
}

test("processor workers on threads of their own read and write stored files at the same time through the worker that holds them", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const store = new InstallStore();
  await store.create("stock-0-part-0.7z", 4);
  store.file("stock-0-part-0.7z").writeAt(0, new Uint8Array([1, 2, 3, 4]));
  await store.create("vendor.img", 4);
  await store.create("odm.img", 3);
  const [vendor, odm] = await Promise.all([
    runCopy(processorOnThread(context, store), { from: "stock-0-part-0.7z", to: "vendor.img", length: 4 }),
    runCopy(processorOnThread(context, store), { from: "stock-0-part-0.7z", to: "odm.img", length: 3 }),
  ]);
  assert.deepEqual(
    [vendor, odm],
    [
      [building("vendor.img", 4), { kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Done, reply: "4 3 2 1" }, readBytes: 4, heldMemory: 0 }],
      [building("odm.img", 3), { kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Done, reply: "3 2 1" }, readBytes: 3, heldMemory: 0 }],
    ],
  );
  assert.deepEqual(
    [store.file("vendor.img").read(0, 4), store.file("odm.img").read(0, 3)],
    [new Uint8Array([4, 3, 2, 1]), new Uint8Array([3, 2, 1])],
  );
});

test("a job on a thread of its own that reaches a missing stored file fails with the refusal of the worker that holds the files", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const store = new InstallStore();
  const name = "a-stored-file-whose-refusal-does-not-fit-the-room-of-the-first-request.img";
  const [reply, ...others] = await runCopy(processorOnThread(context, store), { from: name, to: "vendor.img", length: 4 });
  assert.ok(reply?.kind === CpuReplyKind.Failed && others.length === 0);
  assert.equal(reply.name, "Error");
  assert.match(reply.message, new RegExp(`no stored file ${name}`));
});
