// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { provideGlobal } from "../browser_doubles/globals.ts";
import { blockSiteData } from "../browser_doubles/blocked_site_data.ts";
import { ROOMY_QUOTA, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { WebLocksError, lockRefusal, provideLocksRejectingWith } from "../browser_doubles/web_locks.ts";
import { PHONE_ID } from "../browser_doubles/web_usb.ts";
import { provideWorkersRunningStoredFilesInThread } from "../browser_doubles/stored_file_worker_in_thread.ts";
import { WorkerRole, provideWorkers } from "../browser_doubles/web_workers.ts";
import { COMPILED_ENGINE } from "../engine_doubles/compiled_engine.ts";
import { RELEASE_TAG } from "../engine_doubles/contract_fixtures.ts";
import { FileChoice } from "../store/package_file.ts";
import { StoredFileClient } from "../store/stored_file_client.ts";
import { holdStoredFileHandles } from "../store/stored_file_locks.ts";
import { StoredFileWorkerMessageKind } from "../store/stored_file_worker.ts";
import { StoredFilesUnavailable } from "../store/stored_files_unavailable.ts";
import { InstallSession, type InstallEvents, type MessageOfOngoingRun } from "./install_session.ts";
import { PageMessageKind, WorkerMessageKind } from "./messages.ts";
import { ThrownCauseKind } from "./reported_error.ts";
import { RunStopKind, type RunStop } from "./run_stop.ts";

interface RecordedEvents {
  events: InstallEvents;
  messages: MessageOfOngoingRun[];
  runStops: RunStop[];
}

function recordEvents(): RecordedEvents {
  const messages: MessageOfOngoingRun[] = [];
  const runStops: RunStop[] = [];
  return {
    events: {
      onMessage: (message) => messages.push(message),
      onRunStopped: (stop) => runStops.push(stop),
    },
    messages,
    runStops,
  };
}

function workerFailed(report: string): RunStop {
  return { kind: RunStopKind.WorkerFailed, report };
}

const STORED_PACKAGE = { kind: FileChoice.Stored, name: "package.zip" } as const;

function isolatedPageWithThreads(context: TestContext, threads: number): void {
  provideGlobal(context, globalThis, "crossOriginIsolated", true);
  provideGlobal(context, navigator, "hardwareConcurrency", threads);
  context.mock.timers.enable({ apis: ["setTimeout"] });
}

// Sessions share their locks with every later test of the file, so each ends with its test.
function endedWithTest(context: TestContext, started: InstallSession | RunStop): InstallSession {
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

test("a page without shared memory starts no worker and the session ends with the stored files unavailable for the missing shared memory", (context) => {
  provideGlobal(context, globalThis, "crossOriginIsolated", false);
  const workers = provideWorkers(context);
  const started = [
    InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events),
    InstallSession.savePackage(STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE, recordEvents().events),
    InstallSession.sideload(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events),
  ];
  const noSharedMemory = { kind: RunStopKind.StoredFilesUnavailable, reason: StoredFilesUnavailable.NoSharedMemory };
  assert.deepEqual(started, [noSharedMemory, noSharedMemory, noSharedMemory]);
  assert.deepEqual(workers.all, []);
});

test("a stop of the run that the page reads from the engine worker goes to the page as the stop, any other message it reads as that message, and one it cannot read stops the run as a failed worker", (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recorded.events));
  const retrying = { kind: WorkerMessageKind.Retrying, failedAttempts: 1 };
  const refused = { kind: RunStopKind.StoredFilesUnavailable, reason: StoredFilesUnavailable.StorageRefused };
  workers.engine().sendToPage(retrying);
  workers.engine().sendToPage({ kind: WorkerMessageKind.RunStopped, stop: refused });
  workers.engine().sendUnreadableToPage({ kind: WorkerMessageKind.Retrying });
  assert.deepEqual(
    [recorded.messages, recorded.runStops],
    [[retrying], [refused, workerFailed("The engine worker sent a message that the page cannot read.")]],
  );
});

test("a page that throws on a message of the engine worker stops the run with the thrown error", (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  const events: InstallEvents = {
    ...recorded.events,
    onMessage: () => {
      throw new TypeError("The page cannot show the message.");
    },
  };
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, events));
  workers.engine().sendToPage({ kind: WorkerMessageKind.Retrying, failedAttempts: 1 });
  assert.deepEqual(
    [recorded.runStops, recorded.messages],
    [
      [
        {
          kind: RunStopKind.Thrown,
          cause: { kind: ThrownCauseKind.Error, error: { name: "TypeError", message: "The page cannot show the message." } },
        },
      ],
      [],
    ],
  );
});

test("an error in a worker stops the run as a failed worker with the message of the error", (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.savePackage(STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE, recorded.events));
  workers.engine().fail("The engine ran out of memory.");
  workers.cpu()[0]?.fail("A processor worker ran out of memory.");
  workers.storedFiles().fail("The worker holding the stored files ran out of memory.");
  assert.deepEqual(recorded.runStops, [
    workerFailed("The engine ran out of memory."),
    workerFailed("A processor worker ran out of memory."),
    workerFailed("The worker holding the stored files ran out of memory."),
  ]);
});

test("a worker that fails to start stops the run as a failed worker that says so", (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.savePackage(STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE, recorded.events));
  workers.engine().failToStart();
  assert.deepEqual(recorded.runStops, [workerFailed("A worker of the page failed to start.")]);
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

test("ending a session stops the engine worker and terminates every processor worker, stops the worker holding the stored files once the engine worker says that it ended, and nothing they report after reaches the page", async (context) => {
  isolatedPageWithThreads(context, 2);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  const session = InstallSession.savePackage(STORED_PACKAGE, RELEASE_TAG, COMPILED_ENGINE, recorded.events);
  assert.ok(session instanceof InstallSession);
  session.end();
  assert.equal(workers.all.length, 4);
  assert.ok(workers.engine().stopped);
  assert.ok(workers.cpu().every((worker) => worker.terminated && !worker.stopped));
  workers.engine().sendToPage({ kind: WorkerMessageKind.Retrying, failedAttempts: 1 });
  workers.engine().fail("The engine ran out of memory.");
  await waitForEventLoopTurn();
  const storedFilesStoppedBeforeEngineEnded = workers.storedFiles().stopped;
  workers.engine().sendToPage({ kind: WorkerMessageKind.Ended });
  await waitForEventLoopTurn();
  assert.deepEqual(
    [storedFilesStoppedBeforeEngineEnded, workers.storedFiles().stopped, recorded.messages, recorded.runStops],
    [false, true, [], []],
  );
});

test("a stopped engine worker that does not say it ended within the grace is terminated, and then the worker holding the stored files stops", async (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const session = InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events);
  assert.ok(session instanceof InstallSession);
  session.end();
  await waitForEventLoopTurn();
  const endedWithinGrace = [workers.engine().terminated, workers.storedFiles().stopped];
  context.mock.timers.runAll();
  await waitForEventLoopTurn();
  assert.deepEqual(
    [endedWithinGrace, workers.engine().terminated, workers.storedFiles().stopped],
    [[false, false], true, true],
  );
});

test("a stopped engine worker that says it ended within the grace is not terminated after it", async (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const session = InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events);
  assert.ok(session instanceof InstallSession);
  session.end();
  workers.engine().sendToPage({ kind: WorkerMessageKind.Ended });
  await waitForEventLoopTurn();
  context.mock.timers.runAll();
  assert.deepEqual([workers.engine().terminated, workers.storedFiles().stopped], [false, true]);
});

test("ending a session again sends no second stop to its workers", async (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const session = InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events);
  assert.ok(session instanceof InstallSession);
  session.end();
  session.end();
  workers.engine().sendToPage({ kind: WorkerMessageKind.Ended });
  await waitForEventLoopTurn();
  const stops = [
    workers.engine().pageMessages.filter((message) => message.kind === PageMessageKind.Stop),
    workers.storedFiles().storedFileMessages.filter((message) => message.kind === StoredFileWorkerMessageKind.Stop),
  ];
  assert.deepEqual(stops.map((sent) => sent.length), [1, 1]);
});

test("an engine worker whose script failed to start asks for no stored file, so the worker holding the stored files stops with the end of the session, whether the start failed before the end or after it", async (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const failedBefore = InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events);
  const failedAfter = InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events);
  assert.ok(failedBefore instanceof InstallSession && failedAfter instanceof InstallSession);
  const [engineBefore, engineAfter] = workers.engines();
  assert.ok(engineBefore !== undefined && engineAfter !== undefined);
  engineBefore.failToStart();
  failedBefore.end();
  failedAfter.end();
  engineAfter.failToStart();
  await waitForEventLoopTurn();
  const storedFiles = workers.all.filter((worker) => worker.role === WorkerRole.StoredFiles);
  assert.deepEqual(storedFiles.map((worker) => worker.stopped), [true, true]);
});

test("an engine worker that says it ended before the page stopped it stops the run as a failed worker", (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recorded.events));
  workers.engine().sendToPage({ kind: WorkerMessageKind.Ended });
  assert.deepEqual(
    [recorded.runStops, recorded.messages],
    [[workerFailed("The engine worker ended before the page stopped it.")], []],
  );
});

test("the worker holding the stored files of an ended session answers its engine worker until that worker ended, and the next session starts only once the stored files are closed after it", async (context) => {
  isolatedPageWithThreads(context, 1);
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const workers = provideWorkersRunningStoredFilesInThread(context);
  const ended = InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events);
  assert.ok(ended instanceof InstallSession);
  const [endedEngine] = workers.engines();
  assert.ok(endedEngine !== undefined);
  const start = await endedEngine.firstPageMessage();
  assert.ok(start.kind === PageMessageKind.Install);
  const files = new StoredFileClient(start.storedFiles);
  await files.create("boot.img", 2);
  ended.end();
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  await files.create("vendor.img", 2);
  await waitForEventLoopTurn();
  const [, nextEngine] = workers.engines();
  assert.ok(nextEngine !== undefined);
  const nextStartedBeforeEnd = nextEngine.pageMessages.length > 0;
  endedEngine.sendToPage({ kind: WorkerMessageKind.Ended });
  const nextStart = await nextEngine.firstPageMessage();
  assert.deepEqual([nextStartedBeforeEnd, nextStart.kind], [false, PageMessageKind.Install]);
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

test("a session that ends while it waits never starts its engine worker and reports no stop, and the next session starts", async (context) => {
  isolatedPageWithThreads(context, 1);
  const workers = provideWorkers(context);
  const release = await holdStoredFileHandles();
  const ended = recordEvents();
  const waiting = InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, ended.events);
  assert.ok(waiting instanceof InstallSession);
  waiting.end();
  release();
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recordEvents().events));
  const [endedEngine, nextEngine] = workers.engines();
  assert.ok(endedEngine !== undefined && nextEngine !== undefined);
  await nextEngine.firstPageMessage();
  assert.deepEqual([endedEngine.pageMessages, ended.runStops], [[{ kind: PageMessageKind.Stop }], []]);
});

test("a session in a browser that blocks the data of the site ends as the refused storage, and its workers get no run", async (context) => {
  isolatedPageWithThreads(context, 1);
  blockSiteData(context, provideOriginPrivateFiles(context, ROOMY_QUOTA));
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recorded.events));
  await waitForEventLoopTurn();
  assert.deepEqual(
    [recorded.runStops, recorded.messages, workers.engine().pageMessages, workers.storedFiles().storedFileMessages],
    [[{ kind: RunStopKind.StoredFilesUnavailable, reason: StoredFilesUnavailable.StorageRefused }], [], [], []],
  );
});

test("a session whose lock requests the browser rejects for another reason stops the page with that rejection, and its workers get no run", async (context) => {
  isolatedPageWithThreads(context, 1);
  provideLocksRejectingWith(context, WebLocksError.InvalidState);
  const refusal = lockRefusal(WebLocksError.InvalidState);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.install(RELEASE_TAG, COMPILED_ENGINE, recorded.events));
  await waitForEventLoopTurn();
  assert.deepEqual(
    [recorded.runStops, recorded.messages, workers.engine().pageMessages, workers.storedFiles().storedFileMessages],
    [
      [
        {
          kind: RunStopKind.Thrown,
          cause: { kind: ThrownCauseKind.Error, error: { name: refusal.name, message: refusal.message } },
        },
      ],
      [],
      [],
      [],
    ],
  );
});
