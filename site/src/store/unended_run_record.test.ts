// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { ROOMY_QUOTA, entryNames, provideOriginPrivateFiles, writeStoredFile } from "../browser_doubles/origin_private_files.ts";
import { FileSystemRefusal } from "./file_system_refusal.ts";
import { UnendedRunRecord } from "./unended_run_record.ts";
import { WorkerFileHandles } from "./worker_file_handles.ts";

test("a run finds the readers that a run whose tab died had last", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const diedTab = new WorkerFileHandles();
  const died = await UnendedRunRecord.open(diedTab);
  died.recordReaders(2);
  died.recordReaders(3);
  await diedTab.closeAll();
  assert.equal((await UnendedRunRecord.open(new WorkerFileHandles())).readersOfLastRun, 3);
});

test("a run finds no readers after a run that ended, nor before the first run", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const first = await UnendedRunRecord.open(new WorkerFileHandles());
  assert.equal(first.readersOfLastRun, undefined);
  first.recordReaders(4);
  await first.end();
  assert.deepEqual(await entryNames(files.root), []);
  assert.equal((await UnendedRunRecord.open(new WorkerFileHandles())).readersOfLastRun, undefined);
});

test("a record that fails to open leaves no file behind and fails with the failure of the opening", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const closed = new WorkerFileHandles();
  await closed.closeAll();
  await assert.rejects(UnendedRunRecord.open(closed), { name: FileSystemRefusal.InvalidState });
  assert.deepEqual(await entryNames(files.root), []);
});

test("a record that cannot be read counts as none", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const diedTab = new WorkerFileHandles();
  (await UnendedRunRecord.open(diedTab)).recordReaders(3);
  await diedTab.closeAll();
  const [name] = await entryNames(files.root);
  assert.ok(name !== undefined);
  await writeStoredFile(await files.root.getFileHandle(name), new TextEncoder().encode("{\"readers\": three}"));
  assert.equal((await UnendedRunRecord.open(new WorkerFileHandles())).readersOfLastRun, undefined);
});
