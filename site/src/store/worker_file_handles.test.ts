// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { ROOMY_QUOTA, fileUnlocked, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { FileSystemRefusal } from "./file_system_refusal.ts";
import { STORED_FILE_HANDLES_LOCK } from "./stored_file_locks.ts";
import { WorkerFileHandles } from "./worker_file_handles.ts";

function lockIsFree(): Promise<boolean> {
  return navigator.locks.request(STORED_FILE_HANDLES_LOCK, { ifAvailable: true }, (lock) => lock !== null);
}

test("closing every handle closes the open ones, refuses one still opening and every later one, then frees the lock", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const file = await files.root.getFileHandle("system.img", { create: true });
  const createSyncAccessHandle = file.createSyncAccessHandle?.bind(file);
  assert.ok(createSyncAccessHandle !== undefined);
  const handles = new WorkerFileHandles();
  await handles.open(() => createSyncAccessHandle());
  assert.equal(await lockIsFree(), false);
  const stillOpening = handles.open(() => createSyncAccessHandle());
  await handles.closeAll();
  await assert.rejects(stillOpening, { name: FileSystemRefusal.InvalidState });
  await assert.rejects(handles.open(() => createSyncAccessHandle()), { name: FileSystemRefusal.InvalidState });
  await fileUnlocked(file);
  assert.equal(await lockIsFree(), true);
});
