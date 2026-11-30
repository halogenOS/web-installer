// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { failWhenIdle, waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { provideGlobal } from "../browser_doubles/globals.ts";
import {
  BrowserFileSystemError,
  OriginPrivateFiles,
  ROOMY_QUOTA,
  entryNames,
  provideOriginPrivateFiles,
  writeStoredFile,
} from "../browser_doubles/origin_private_files.ts";
import { blockSiteData } from "../browser_doubles/blocked_site_data.ts";
import { provideWorkersRunningStoredFilesInThread } from "../browser_doubles/stored_file_worker_in_thread.ts";
import { pendingLocks } from "../browser_doubles/web_locks.ts";
import { provideWorkers, type StartedWorkers } from "../browser_doubles/web_workers.ts";
import { createPackageFile, openRunRecordFile, storedPackageName } from "./install_store.ts";
import { DeletionEnd, KeptSizeKind, deleteKeptDownloads, readKeptSize, type KeptSize } from "./kept_downloads.ts";
import { StoredFileLock, holdStoredFileHandles, runSessionAlone } from "./stored_file_locks.ts";
import { StoredFilesUnavailable } from "./stored_files_unavailable.ts";

interface PageWithStoredFiles {
  files: OriginPrivateFiles;
  workers: StartedWorkers;
}

function pageWithStoredFiles(context: TestContext): PageWithStoredFiles {
  provideGlobal(context, globalThis, "crossOriginIsolated", true);
  return {
    files: provideOriginPrivateFiles(context, ROOMY_QUOTA),
    workers: provideWorkersRunningStoredFilesInThread(context),
  };
}

function ignoreListed(): void {
  return undefined;
}

async function folderLeftByDeletion(files: OriginPrivateFiles): Promise<FileSystemDirectoryHandle> {
  await deleteKeptDownloads(ignoreListed);
  const [name, ...others] = await entryNames(files.root);
  assert.ok(name !== undefined && others.length === 0);
  return files.root.getDirectoryHandle(name);
}

async function keepFile(folder: FileSystemDirectoryHandle, name: string, bytes: number): Promise<void> {
  await writeStoredFile(await folder.getFileHandle(name, { create: true }), new Uint8Array(bytes));
}

async function keepPackage(name: string, bytes: number): Promise<FileSystemFileHandle> {
  const file = await createPackageFile(name);
  await writeStoredFile(file, new Uint8Array(bytes));
  return file;
}

function holdSession(): { started: Promise<void>; end: () => void } {
  const ended = new AbortController();
  const started = new Promise<void>((resolve) => {
    void runSessionAlone(ended.signal, resolve);
  });
  return { started: failWhenIdle(started), end: () => ended.abort() };
}

function kept(size: number): KeptSize {
  return { kind: KeptSizeKind.Kept, size };
}

test("the kept size is the sum of every stored file, in nested folders too, and the stored zip", async (context) => {
  const { files } = pageWithStoredFiles(context);
  const folder = await folderLeftByDeletion(files);
  await keepFile(folder, "vendor.store", 300);
  await keepFile(await folder.getDirectoryHandle("left-over", { create: true }), "stock-0-part-0.7z", 20);
  await keepPackage("halogenOS_Pong.zip", 4);
  assert.deepEqual(await readKeptSize(), kept(324));
});

test("the record of a run that did not end counts as kept and goes with the deletion", async (context) => {
  const { files } = pageWithStoredFiles(context);
  const folder = await folderLeftByDeletion(files);
  await keepFile(folder, "vendor.store", 300);
  await writeStoredFile(await openRunRecordFile(), new TextEncoder().encode('{"readers":4}'));
  const sizeBefore = await readKeptSize();
  const deletion = await deleteKeptDownloads(ignoreListed);
  assert.deepEqual(
    [sizeBefore, deletion, await entryNames(files.root), await readKeptSize()],
    [kept(313), { kind: DeletionEnd.Deleted }, ["install"], { kind: KeptSizeKind.None }],
  );
});

test("a file of any name at the top of page storage counts as kept and goes with the deletion", async (context) => {
  const { files } = pageWithStoredFiles(context);
  const folder = await folderLeftByDeletion(files);
  await keepFile(folder, "vendor.store", 300);
  await keepFile(files.root, "written-by-a-later-page.bin", 7);
  const sizeBefore = await readKeptSize();
  const deletion = await deleteKeptDownloads(ignoreListed);
  assert.deepEqual(
    [sizeBefore, deletion, await entryNames(files.root), await readKeptSize()],
    [kept(307), { kind: DeletionEnd.Deleted }, ["install"], { kind: KeptSizeKind.None }],
  );
});

test("reading the size of nothing kept finds no size and creates no folder", async (context) => {
  const { files } = pageWithStoredFiles(context);
  assert.deepEqual(await readKeptSize(), { kind: KeptSizeKind.None });
  assert.deepEqual(await entryNames(files.root), []);
});

test("an empty file that an earlier run left reads as 0 bytes kept", async (context) => {
  const { files } = pageWithStoredFiles(context);
  await keepFile(await folderLeftByDeletion(files), "boot.img", 0);
  assert.deepEqual(await readKeptSize(), kept(0));
});

test("deleting reports the size listed right before, empties the stored files and removes the stored zip", async (context) => {
  const { files } = pageWithStoredFiles(context);
  const folder = await folderLeftByDeletion(files);
  await keepFile(folder, "vendor.store", 300);
  const zip = await keepPackage("halogenOS_Pong.zip", 4);
  const listed: KeptSize[] = [];
  const deletion = await deleteKeptDownloads((before) => listed.push(before));
  assert.deepEqual([deletion, listed], [{ kind: DeletionEnd.Deleted }, [kept(304)]]);
  assert.deepEqual(
    [await entryNames(folder), await storedPackageName(zip), await readKeptSize()],
    [[], undefined, { kind: KeptSizeKind.None }],
  );
});

test("a deletion the browser refuses fails with the browser's error and reports what is left", async (context) => {
  const { files } = pageWithStoredFiles(context);
  await keepFile(await folderLeftByDeletion(files), "vendor.store", 300);
  const zip = await keepPackage("halogenOS_Pong.zip", 4);
  assert.ok(zip.createSyncAccessHandle !== undefined);
  const open = await zip.createSyncAccessHandle();
  const deletion = await deleteKeptDownloads(ignoreListed);
  open.close();
  assert.ok(deletion.kind === DeletionEnd.Failed);
  assert.deepEqual([deletion.error.name, deletion.left], [BrowserFileSystemError.NoModificationAllowed, kept(4)]);
});

test("a stored file the browser refuses to delete leaves the stored zip and the run record to be deleted all the same", async (context) => {
  const { files } = pageWithStoredFiles(context);
  const folder = await folderLeftByDeletion(files);
  await keepFile(folder, "vendor.store", 300);
  const store = await folder.getFileHandle("vendor.store");
  const zip = await keepPackage("halogenOS_Pong.zip", 4);
  await writeStoredFile(await openRunRecordFile(), new TextEncoder().encode('{"readers":4}'));
  assert.ok(store.createSyncAccessHandle !== undefined);
  const open = await store.createSyncAccessHandle();
  const deletion = await deleteKeptDownloads(ignoreListed);
  open.close();
  assert.ok(deletion.kind === DeletionEnd.Failed);
  assert.deepEqual(
    [deletion.error.name, deletion.left, await storedPackageName(zip), await entryNames(files.root)],
    [BrowserFileSystemError.NoModificationAllowed, kept(300), undefined, ["install"]],
  );
});

test("a stored-file worker that fails to start leaves the size unknown with that failure, and the next session starts", async (context) => {
  provideGlobal(context, globalThis, "crossOriginIsolated", true);
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const workers = provideWorkers(context);
  const reading = readKeptSize();
  await waitForEventLoopTurn();
  workers.storedFiles().failToStart();
  assert.deepEqual(await reading, {
    kind: KeptSizeKind.Unknown,
    error: { name: "StoredFileWorkerCrashError", message: "The worker that holds the stored files failed to start." },
  });
  const session = holdSession();
  await session.started;
  session.end();
});

test("a page without cross-origin isolation starts no worker, and its size and deletion report the missing shared memory", async (context) => {
  provideGlobal(context, globalThis, "crossOriginIsolated", false);
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const workers = provideWorkers(context);
  assert.deepEqual(
    [await readKeptSize(), await deleteKeptDownloads(ignoreListed), workers.all],
    [
      { kind: KeptSizeKind.Unavailable, reason: StoredFilesUnavailable.NoSharedMemory },
      { kind: DeletionEnd.Unavailable, reason: StoredFilesUnavailable.NoSharedMemory },
      [],
    ],
  );
});

test("a browser that refuses the page its storage leaves the size and the deletion unavailable for the refused storage", async (context) => {
  const { files } = pageWithStoredFiles(context);
  files.rejectGetDirectory(context);
  assert.deepEqual(
    [await readKeptSize(), await deleteKeptDownloads(ignoreListed)],
    [
      { kind: KeptSizeKind.Unavailable, reason: StoredFilesUnavailable.StorageRefused },
      { kind: DeletionEnd.Unavailable, reason: StoredFilesUnavailable.StorageRefused },
    ],
  );
});

test("a browser that blocks the data of the site leaves the size and the deletion unavailable for the refused storage, and starts no worker", async (context) => {
  const { files, workers } = pageWithStoredFiles(context);
  blockSiteData(context, files);
  assert.deepEqual(
    [await readKeptSize(), await deleteKeptDownloads(ignoreListed), workers.all],
    [
      { kind: KeptSizeKind.Unavailable, reason: StoredFilesUnavailable.StorageRefused },
      { kind: DeletionEnd.Unavailable, reason: StoredFilesUnavailable.StorageRefused },
      [],
    ],
  );
});

test("another error of the browser storage, here a file where the store keeps its folder, leaves the size unknown with that error", async (context) => {
  const { files } = pageWithStoredFiles(context);
  const { name } = await folderLeftByDeletion(files);
  await files.root.removeEntry(name);
  await files.root.getFileHandle(name, { create: true });
  // getDirectoryHandle() rejects with a TypeMismatchError where the name belongs to a file:
  // https://fs.spec.whatwg.org/#dom-filesystemdirectoryhandle-getdirectoryhandle (checked 2026-11-30).
  const size = await readKeptSize();
  assert.ok(size.kind === KeptSizeKind.Unknown);
  assert.equal(size.error.name, BrowserFileSystemError.TypeMismatch);
});

test("a listing waits until the running session has ended", async (context) => {
  const { files, workers } = pageWithStoredFiles(context);
  await keepFile(await folderLeftByDeletion(files), "vendor.store", 300);
  const startedBefore = workers.all.length;
  const session = holdSession();
  await session.started;
  const reading = readKeptSize();
  await waitForEventLoopTurn();
  const startedDuringSession = workers.all.length - startedBefore;
  session.end();
  assert.deepEqual([startedDuringSession, await reading], [0, kept(300)]);
});

test("a session that asks to start during a deletion starts once the files are gone", async (context) => {
  const { files } = pageWithStoredFiles(context);
  const folder = await folderLeftByDeletion(files);
  await keepFile(folder, "vendor.store", 300);
  const deleting = deleteKeptDownloads(ignoreListed);
  const session = holdSession();
  await session.started;
  const leftAtSessionStart = await entryNames(folder);
  session.end();
  await deleting;
  assert.deepEqual(leftAtSessionStart, []);
});

test("a deletion waits while a worker of an ended session still holds stored files", async (context) => {
  const { files } = pageWithStoredFiles(context);
  const folder = await folderLeftByDeletion(files);
  await keepFile(folder, "vendor.store", 300);
  const release = await holdStoredFileHandles();
  const deleting = deleteKeptDownloads(ignoreListed);
  await waitForEventLoopTurn();
  const pending = await pendingLocks();
  const leftWhileHeld = await entryNames(folder);
  release();
  await deleting;
  assert.deepEqual(
    [pending?.map(({ name }) => name), leftWhileHeld, await entryNames(folder)],
    [[StoredFileLock.StoredFileHandles], ["vendor.store"], []],
  );
});
