// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { UsbSystemDouble } from "../browser_doubles/web_usb.ts";
import { WorkerScopeDouble } from "../browser_doubles/web_workers.ts";
import { runEngineWorker, type EngineWorkerScope } from "./engine_worker.ts";
import { PageMessageKind, type WorkerMessage } from "./messages.ts";

test("an engine worker told to stop ends once it has closed its stored files", async () => {
  const scope: EngineWorkerScope & WorkerScopeDouble<WorkerMessage> = Object.assign(
    new WorkerScopeDouble<WorkerMessage>(),
    { navigator: { usb: new UsbSystemDouble([]) } },
  );
  runEngineWorker(scope, {
    init: () => Promise.resolve(),
    install: () => Promise.reject(new Error("The test does not run an install.")),
    savePackage: () => Promise.reject(new Error("The test does not save a package.")),
    sideloadPackage: () => Promise.reject(new Error("The test does not sideload a package.")),
    sideloadSavedPackage: () => Promise.reject(new Error("The test does not sideload a saved package.")),
    pauseBeforeRetry: () => undefined,
  });
  scope.receive({ kind: PageMessageKind.Stop });
  await waitForEventLoopTurn();
  assert.equal(scope.closed, true);
});
