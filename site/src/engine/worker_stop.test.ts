// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { UsbSystemDouble } from "../browser_doubles/web_usb.ts";
import { WorkerScopeDouble } from "../browser_doubles/web_workers.ts";
import { CpuEngineDouble } from "../engine_doubles/cpu_worker_double.ts";
import { runCpuWorker } from "./cpu_worker.ts";
import { runEngineWorker, type EngineWorkerScope } from "./engine_worker.ts";
import { PageMessageKind, type WorkerMessage } from "./messages.ts";

// Each worker closes the stored files of the whole test process, so the tests of the stop have a file of their own.

test("a processor worker told to stop ends once it has closed its stored files", async () => {
  const scope = new WorkerScopeDouble<never>();
  runCpuWorker(scope, new CpuEngineDouble());
  scope.receive({ kind: PageMessageKind.Stop });
  await waitForEventLoopTurn();
  assert.equal(scope.closed, true);
});

test("an engine worker told to stop ends once it has closed its stored files", async () => {
  const scope: EngineWorkerScope & WorkerScopeDouble<WorkerMessage> = Object.assign(
    new WorkerScopeDouble<WorkerMessage>(),
    { navigator: { usb: new UsbSystemDouble([]) } },
  );
  runEngineWorker(scope, {
    init: () => Promise.resolve({}),
    install: () => Promise.reject(new Error("The test does not run an install.")),
    savePackage: () => Promise.reject(new Error("The test does not save a package.")),
    pauseBeforeRetry: () => undefined,
  });
  scope.receive({ kind: PageMessageKind.Stop });
  await waitForEventLoopTurn();
  assert.equal(scope.closed, true);
});
