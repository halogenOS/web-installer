// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { provideGlobal } from "../browser_doubles/globals.ts";
import { PHONE_ID } from "../browser_doubles/web_usb.ts";
import { provideWorkers } from "../browser_doubles/web_workers.ts";
import { COMPILED_ENGINE } from "../engine_doubles/compiled_engine.ts";
import { RELEASE_TAG } from "../engine_doubles/contract_fixtures.ts";
import { FileChoice } from "../store/package_file.ts";
import { holdStoredFileHandles } from "../store/stored_file_locks.ts";
import { StoredFileWorkerMessageKind } from "../store/stored_file_worker.ts";
import type { InstallFailure } from "../wasm/contract.ts";
import { sharedMemoryUnavailable } from "./install_failure.ts";
import { InstallSession, type InstallEvents } from "./install_session.ts";
import { PageMessageKind, WorkerMessageKind, type WorkerMessage } from "./messages.ts";

interface RecordedEvents {
  events: InstallEvents;
  messages: WorkerMessage[];
  crashes: string[];
}

function recordEvents(): RecordedEvents {
  const messages: WorkerMessage[] = [];
  const crashes: string[] = [];
  return {
    events: { onMessage: (message) => messages.push(message), onCrash: (report) => crashes.push(report) },
    messages,
    crashes,
  };
}

const STORED_PACKAGE = { kind: FileChoice.Stored, name: "package.zip" } as const;

function isolatedPageWithThreads(context: TestContext, threads: number): void {
  provideGlobal(context, globalThis, "crossOriginIsolated", true);
  provideGlobal(context, navigator, "hardwareConcurrency", threads);
}

// Sessions share their locks with every later test of the file, so each ends with its test.
function endedWithTest(context: TestContext, started: InstallSession | InstallFailure): InstallSession {
  assert.ok(started instanceof InstallSession);
  context.after(() => {
    started.end();
  });
  return started;
}

async function deliveredBetween(from: MessagePort, to: MessagePort, value: number): Promise<number | undefined> {
  const arrived = new Promise<number | undefined>((resolve) => {
    to.onmessage = (event: MessageEvent<unknown>) => {
      resolve(typeof event.data === "number" ? event.data : undefined);
    };
  });
  from.postMessage(value);
  return arrived;
}

test("an install starts the engine worker with the release, the compiled engine and one processor worker for each hardware thread", async (context) => {
  isolatedPageWithThreads(context, 2);
  const workers = provideWorkers(context);
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  const [start, ...later] = [await workers.engine().firstPageMessage(), ...workers.engine().pageMessages.slice(1)];
  assert.ok(start.kind === PageMessageKind.Install);
  assert.equal(start.engine, COMPILED_ENGINE);
  assert.deepEqual([start.releaseTag, start.cpuPorts.length, later], [RELEASE_TAG, 2, []]);
  assert.equal(workers.cpu().length, 2);
});

test("a sideload starts the engine worker with the release, the compiled engine and one processor worker for each hardware thread", async (context) => {
  isolatedPageWithThreads(context, 2);
  const workers = provideWorkers(context);
  endedWithTest(context, InstallSession.sideload(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  const start = await workers.engine().firstPageMessage();
  assert.ok(start.kind === PageMessageKind.Sideload);
  assert.equal(start.engine, COMPILED_ENGINE);
  assert.deepEqual([start.releaseTag, start.cpuPorts.length], [RELEASE_TAG, 2]);
});

test("a page without shared memory starts no worker and the session ends as a failure that says so", (context) => {
  provideGlobal(context, globalThis, "crossOriginIsolated", false);
  const workers = provideWorkers(context);
  const started = [
    InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events),
    InstallSession.savePackage(STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE, recordEvents().events),
    InstallSession.sideload(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events),
  ];
  assert.deepEqual(started, [sharedMemoryUnavailable(), sharedMemoryUnavailable(), sharedMemoryUnavailable()]);
  assert.deepEqual(workers.all, []);
});

test("a message of the engine worker that the page reads goes to the page, and any other is a crash", (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recorded.events));
  const retrying = { kind: WorkerMessageKind.Retrying, failedAttempts: 1 };
  workers.engine().sendToPage(retrying);
  workers.engine().sendUnreadableToPage({ kind: WorkerMessageKind.Retrying });
  assert.deepEqual(recorded.messages, [retrying]);
  assert.equal(recorded.crashes.length, 1);
});

test("an error in a worker is a crash with the message of the error", (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.savePackage(STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE, recorded.events));
  workers.engine().fail("The engine ran out of memory.");
  workers.cpu()[0]?.fail("A processor worker ran out of memory.");
  workers.storedFiles().fail("The worker holding the stored files ran out of memory.");
  assert.deepEqual(recorded.crashes, [
    "The engine ran out of memory.",
    "A processor worker ran out of memory.",
    "The worker holding the stored files ran out of memory.",
  ]);
});

test("a worker that fails to start is a crash that says so", (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.savePackage(STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE, recorded.events));
  workers.engine().failToStart();
  assert.deepEqual(recorded.crashes, ["A worker of the page failed to start."]);
});

test("each processor worker has the compiled engine, a channel to the engine worker for tasks and one to the worker holding the stored files, and so has the engine worker", async (context) => {
  isolatedPageWithThreads(context, 3);
  const workers = provideWorkers(context);
  endedWithTest(context, InstallSession.savePackage(STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  const start = await workers.engine().firstPageMessage();
  assert.ok(start.kind === PageMessageKind.SavePackage);
  assert.deepEqual([start.target, start.releaseTag, start.engine], [STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE]);
  const [serve, ...laterServes] = workers.storedFiles().storedFileMessages;
  assert.ok(serve?.kind === StoredFileWorkerMessageKind.Serve && laterServes.length === 0);
  const [engineFiles, ...cpuFiles] = serve.ports;
  assert.ok(engineFiles !== undefined);
  assert.equal(await deliveredBetween(start.storedFiles, engineFiles, 7), 7);
  const cpuStarts = workers.cpu().flatMap((worker) => worker.cpuStarts);
  assert.deepEqual([cpuStarts.length, start.cpuPorts.length, cpuFiles.length], [3, 3, 3]);
  for (const [index, { tasks, storedFiles, engine }] of cpuStarts.entries()) {
    assert.equal(engine, COMPILED_ENGINE);
    const enginePort: MessagePort | undefined = start.cpuPorts[index];
    const servedPort: MessagePort | undefined = cpuFiles[index];
    assert.ok(enginePort !== undefined && servedPort !== undefined);
    assert.equal(await deliveredBetween(enginePort, tasks, index), index);
    assert.equal(await deliveredBetween(storedFiles, servedPort, index), index);
  }
});

test("a chosen phone and picked files go to the engine worker", async (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const session = endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  await workers.engine().firstPageMessage();
  const files = [new File([new Uint8Array([1])], "stock.zip")];
  session.choosePhone(PHONE_ID, 0);
  session.pickFiles(files);
  assert.deepEqual(workers.engine().pageMessages.slice(1), [
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 },
    { kind: PageMessageKind.FilesPicked, files },
  ]);
});

test("ending a session stops the engine worker and the worker holding the stored files, terminates every processor worker, and nothing they report after reaches the page", (context) => {
  isolatedPageWithThreads(context, 2);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  const session = InstallSession.savePackage(STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE, recorded.events);
  assert.ok(session instanceof InstallSession);
  session.end();
  assert.equal(workers.all.length, 4);
  assert.ok(workers.engine().stopped && workers.storedFiles().stopped);
  assert.ok(workers.cpu().every((worker) => worker.terminated && !worker.stopped));
  workers.engine().sendToPage({ kind: WorkerMessageKind.Retrying, failedAttempts: 1 });
  workers.engine().fail("The engine ran out of memory.");
  assert.deepEqual([recorded.messages, recorded.crashes], [[], []]);
});

test("a session starts its engine worker once the session before it has ended", async (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const first = endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  const [firstEngine, secondEngine] = workers.engines();
  assert.ok(firstEngine !== undefined && secondEngine !== undefined);
  await firstEngine.firstPageMessage();
  await waitForEventLoopTurn();
  assert.deepEqual(secondEngine.pageMessages, []);
  first.end();
  const start = await secondEngine.firstPageMessage();
  assert.equal(start.kind, PageMessageKind.Install);
});

test("a session starts its engine worker once no worker of an earlier session holds a stored file", async (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const release = await holdStoredFileHandles();
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  await waitForEventLoopTurn();
  assert.deepEqual([workers.engine().pageMessages, workers.storedFiles().storedFileMessages], [[], []]);
  release();
  await workers.engine().firstPageMessage();
});

test("a session that ends while it waits never starts its engine worker, and the next session starts", async (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const release = await holdStoredFileHandles();
  const waiting = InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events);
  assert.ok(waiting instanceof InstallSession);
  waiting.end();
  release();
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  const [endedEngine, nextEngine] = workers.engines();
  assert.ok(endedEngine !== undefined && nextEngine !== undefined);
  await nextEngine.firstPageMessage();
  assert.deepEqual(endedEngine.pageMessages, [{ kind: PageMessageKind.Stop }]);
});
