// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { failWhenIdle } from "../browser_doubles/event_loop.ts";
import { ROOMY_QUOTA, entryNames, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { StoredFileClient } from "./stored_file_client.ts";
import {
  StoredFileWorkerMessageKind,
  runStoredFileWorker,
  type StoredFileWorkerMessage,
  type StoredFileWorkerScope,
} from "./stored_file_worker.ts";
import { WorkerFileHandles } from "./worker_file_handles.ts";

function send(scope: StoredFileWorkerScope, message: StoredFileWorkerMessage): void {
  scope.onmessage?.(new MessageEvent("message", { data: message }));
}

test("a stopped worker removes the session files and keeps every other stored file before it ends", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const scope: StoredFileWorkerScope = { onmessage: null, close: () => undefined };
  const ended = new Promise<void>((resolve) => {
    scope.close = () => {
      resolve();
    };
  });
  runStoredFileWorker(scope, new WorkerFileHandles());
  const { port1, port2 } = new MessageChannel();
  context.after(() => {
    port1.close();
  });
  send(scope, { kind: StoredFileWorkerMessageKind.Serve, ports: [port1] });
  const client = new StoredFileClient(port2);
  await client.create("boot.img", 2);
  await client.createSessionFile("package.zip", 3);

  send(scope, { kind: StoredFileWorkerMessageKind.Stop });
  await failWhenIdle(ended);

  const [folder] = await entryNames(files.root);
  assert.ok(folder !== undefined);
  assert.deepEqual(await entryNames(await files.root.getDirectoryHandle(folder)), ["boot.img"]);
});
