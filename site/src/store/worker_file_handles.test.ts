// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { blockSiteData } from "../browser_doubles/blocked_site_data.ts";
import { failWhenIdle } from "../browser_doubles/event_loop.ts";
import { ROOMY_QUOTA, fileUnlocked, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { lockIsFree } from "../browser_doubles/web_locks.ts";
import { StorageRefusedError } from "./storage_refused_error.ts";
import { FileSystemRefusal } from "./file_system_refusal.ts";
import { StoredFileLock } from "./stored_file_locks.ts";
import { WorkerFileHandles } from "./worker_file_handles.ts";

test("closing every handle closes the open ones, refuses one still opening and every later one, then frees the lock", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const file = await files.root.getFileHandle("system.img", { create: true });
  const createSyncAccessHandle = file.createSyncAccessHandle?.bind(file);
  assert.ok(createSyncAccessHandle !== undefined);
  const handles = new WorkerFileHandles();
  await handles.open(() => createSyncAccessHandle());
  assert.equal(await lockIsFree(StoredFileLock.StoredFileHandles), false);
  const stillOpening = handles.open(() => createSyncAccessHandle());
  await handles.closeAll();
  await assert.rejects(stillOpening, { name: FileSystemRefusal.InvalidState });
  await assert.rejects(handles.open(() => createSyncAccessHandle()), { name: FileSystemRefusal.InvalidState });
  await fileUnlocked(file);
  assert.equal(await lockIsFree(StoredFileLock.StoredFileHandles), true);
});

test("a browser that blocks the data of the site fails the open with the refused storage before it opens a file, and closing every handle still ends", async (context) => {
  blockSiteData(context, provideOriginPrivateFiles(context, ROOMY_QUOTA));
  const opened: string[] = [];
  const handles = new WorkerFileHandles();
  await assert.rejects(
    failWhenIdle(
      handles.open(() => {
        opened.push("system.img");
        return Promise.reject(new Error("The test opens no file."));
      }),
    ),
    StorageRefusedError,
  );
  await failWhenIdle(handles.closeAll());
  assert.deepEqual(opened, []);
});
