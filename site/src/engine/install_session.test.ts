// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { provideGlobal } from "../browser_doubles/globals.ts";
import { ROOMY_QUOTA, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { PHONE_ID } from "../browser_doubles/web_usb.ts";
import { provideWorkers } from "../browser_doubles/web_workers.ts";
import { RELEASE_TAG } from "../engine_doubles/contract_fixtures.ts";
import { holdStoredFileHandles } from "../store/stored_file_locks.ts";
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

// Sessions share their locks with every later test of the file, so each ends with its test.
function endedWithTest(context: TestContext, session: InstallSession): InstallSession {
  context.after(() => {
    session.end();
  });
  return session;
}

test("an install starts the engine worker with the phone, the release and one processor worker for each hardware thread", async (context) => {
  provideGlobal(context, navigator, "hardwareConcurrency", 2);
  const workers = provideWorkers(context);
  endedWithTest(context, InstallSession.install(PHONE_ID, RELEASE_TAG, recordEvents().events));
  await workers.engine().firstReceived();
  const [start, ...later] = workers.engine().received;
  assert.ok(start !== undefined && !(start instanceof MessagePort) && start.kind === PageMessageKind.Install);
  assert.deepEqual([start.phone, start.releaseTag, start.cpuPorts.length, later], [PHONE_ID, RELEASE_TAG, 2, []]);
  assert.equal(workers.cpu().length, 2);
});

test("a message of the engine worker that the page reads goes to the page, and any other is a crash", (context) => {
  provideGlobal(context, navigator, "hardwareConcurrency", 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  endedWithTest(context, InstallSession.install(PHONE_ID, RELEASE_TAG, recorded.events));
  const retrying = { kind: WorkerMessageKind.Retrying, failedAttempts: 1 };
  workers.engine().sendToPage(retrying);
  workers.engine().sendUnreadableToPage({ kind: WorkerMessageKind.Retrying });
  assert.deepEqual(recorded.messages, [retrying]);
  assert.equal(recorded.crashes.length, 1);
});

test("an error in a worker is a crash with the message of the error", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  provideGlobal(context, navigator, "hardwareConcurrency", 1);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  const file = await files.root.getFileHandle("package.zip", { create: true });
  endedWithTest(context, InstallSession.savePackage(file, RELEASE_TAG, recorded.events));
  workers.engine().fail("The engine ran out of memory.");
  workers.cpu()[0]?.fail("A processor worker ran out of memory.");
  assert.deepEqual(recorded.crashes, ["The engine ran out of memory.", "A processor worker ran out of memory."]);
});

test("saving a package starts one processor worker for each hardware thread, each linked to the engine worker by a channel", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  provideGlobal(context, navigator, "hardwareConcurrency", 3);
  const workers = provideWorkers(context);
  const file = await files.root.getFileHandle("package.zip", { create: true });
  endedWithTest(context, InstallSession.savePackage(file, RELEASE_TAG, recordEvents().events));
  const start = await workers.engine().firstReceived();
  assert.ok(start !== undefined && !(start instanceof MessagePort) && start.kind === PageMessageKind.SavePackage);
  assert.equal(start.file, file);
  assert.equal(start.releaseTag, RELEASE_TAG);
  const cpuPorts = workers.cpu().map((worker) => worker.received);
  assert.equal(cpuPorts.length, 3);
  assert.equal(start.cpuPorts.length, 3);
  for (const [index, enginePort] of start.cpuPorts.entries()) {
    const [workerPort] = cpuPorts[index] ?? [];
    assert.ok(workerPort instanceof MessagePort);
    const arrived = new Promise<number | undefined>((resolve) => {
      workerPort.onmessage = (event: MessageEvent<unknown>) => {
        resolve(typeof event.data === "number" ? event.data : undefined);
      };
    });
    enginePort.postMessage(index);
    assert.equal(await arrived, index);
  }
});

test("a new choice of phone and picked files go to the engine worker", async (context) => {
  provideGlobal(context, navigator, "hardwareConcurrency", 1);
  const workers = provideWorkers(context);
  const session = endedWithTest(context, InstallSession.install(PHONE_ID, RELEASE_TAG, recordEvents().events));
  await workers.engine().firstReceived();
  const files = [new File([new Uint8Array([1])], "stock.zip")];
  session.choosePhoneAgain(PHONE_ID);
  session.pickFiles(files);
  assert.deepEqual(workers.engine().received.slice(1), [
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID },
    { kind: PageMessageKind.FilesPicked, files },
  ]);
});

test("ending a session stops the engine worker and every processor worker, and nothing they report after reaches the page", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  provideGlobal(context, navigator, "hardwareConcurrency", 2);
  const workers = provideWorkers(context);
  const recorded = recordEvents();
  const session = InstallSession.savePackage(
    await files.root.getFileHandle("package.zip", { create: true }),
    RELEASE_TAG,
    recorded.events,
  );
  session.end();
  assert.equal(workers.all.length, 3);
  assert.ok(workers.all.every((worker) => worker.stopped));
  workers.engine().sendToPage({ kind: WorkerMessageKind.Retrying, failedAttempts: 1 });
  workers.engine().fail("The engine ran out of memory.");
  assert.deepEqual([recorded.messages, recorded.crashes], [[], []]);
});

test("a session starts its engine worker once the session before it has ended", async (context) => {
  provideGlobal(context, navigator, "hardwareConcurrency", 1);
  const workers = provideWorkers(context);
  const first = endedWithTest(context, InstallSession.install(PHONE_ID, RELEASE_TAG, recordEvents().events));
  endedWithTest(context, InstallSession.install(PHONE_ID, RELEASE_TAG, recordEvents().events));
  const [firstEngine, secondEngine] = workers.engines();
  assert.ok(firstEngine !== undefined && secondEngine !== undefined);
  await firstEngine.firstReceived();
  await waitForEventLoopTurn();
  assert.deepEqual(secondEngine.received, []);
  first.end();
  const start = await secondEngine.firstReceived();
  assert.ok(!(start instanceof MessagePort) && start.kind === PageMessageKind.Install);
});

test("a session starts its engine worker once no worker of an earlier session holds a stored file", async (context) => {
  provideGlobal(context, navigator, "hardwareConcurrency", 1);
  const workers = provideWorkers(context);
  const release = await holdStoredFileHandles();
  endedWithTest(context, InstallSession.install(PHONE_ID, RELEASE_TAG, recordEvents().events));
  await waitForEventLoopTurn();
  assert.deepEqual(workers.engine().received, []);
  release();
  await workers.engine().firstReceived();
});

test("a session that ends while it waits never starts its engine worker, and the next session starts", async (context) => {
  provideGlobal(context, navigator, "hardwareConcurrency", 1);
  const workers = provideWorkers(context);
  const release = await holdStoredFileHandles();
  InstallSession.install(PHONE_ID, RELEASE_TAG, recordEvents().events).end();
  release();
  endedWithTest(context, InstallSession.install(PHONE_ID, RELEASE_TAG, recordEvents().events));
  const [endedEngine, nextEngine] = workers.engines();
  assert.ok(endedEngine !== undefined && nextEngine !== undefined);
  await nextEngine.firstReceived();
  assert.deepEqual(endedEngine.received, [{ kind: PageMessageKind.Stop }]);
});
