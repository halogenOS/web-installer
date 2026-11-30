// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { watch } from "vue";
import { provideGlobal } from "../browser_doubles/globals.ts";
import {
  BrowserFileSystemError,
  OriginPrivateFiles,
  ROOMY_QUOTA,
  provideOriginPrivateFiles,
  writeStoredFile,
} from "../browser_doubles/origin_private_files.ts";
import { provideWorkersRunningStoredFilesInThread } from "../browser_doubles/stored_file_worker_in_thread.ts";
import { WebLocksError, lockRefusal, provideLocksRejectingWith } from "../browser_doubles/web_locks.ts";
import { ThrownCauseKind } from "../engine/reported_error.ts";
import { createPackageFile } from "../store/install_store.ts";
import { StoredFilesUnavailable } from "../store/stored_files_unavailable.ts";
import { KeptDownloadsStateKind, useKeptDownloads, type KeptDownloadsState } from "./kept_downloads_state.ts";

const ZIP = "halogenOS_Pong.zip";

function pageWithStoredFiles(context: TestContext, isolated = true): OriginPrivateFiles {
  provideGlobal(context, globalThis, "crossOriginIsolated", isolated);
  provideWorkersRunningStoredFilesInThread(context);
  return provideOriginPrivateFiles(context, ROOMY_QUOTA);
}

async function keepZip(bytes: number): Promise<FileSystemFileHandle> {
  const file = await createPackageFile(ZIP);
  await writeStoredFile(file, new Uint8Array(bytes));
  return file;
}

function statesShownBy(kept: ReturnType<typeof useKeptDownloads>): KeptDownloadsState[] {
  const shown: KeptDownloadsState[] = [];
  watch(kept.state, (state) => shown.push(state), { flush: "sync" });
  return shown;
}

function kept(size: number): KeptDownloadsState {
  return { kind: KeptDownloadsStateKind.Kept, size };
}

test("the state reads as reading before the first read, and as none when nothing is kept", async (context) => {
  pageWithStoredFiles(context);
  const keptDownloads = useKeptDownloads();
  const before = keptDownloads.state.value;
  await keptDownloads.read();
  assert.deepEqual(
    [before, keptDownloads.state.value],
    [{ kind: KeptDownloadsStateKind.Reading }, { kind: KeptDownloadsStateKind.None }],
  );
});

test("the state shows the kept size", async (context) => {
  pageWithStoredFiles(context);
  await keepZip(300);
  const keptDownloads = useKeptDownloads();
  await keptDownloads.read();
  assert.deepEqual(keptDownloads.state.value, kept(300));
});

test("on a page without cross-origin isolation, reading and deleting both leave the stored files unavailable for the missing shared memory", async (context) => {
  pageWithStoredFiles(context, false);
  const keptDownloads = useKeptDownloads();
  await keptDownloads.read();
  const read = keptDownloads.state.value;
  await keptDownloads.remove();
  const unavailable = { kind: KeptDownloadsStateKind.Unavailable, reason: StoredFilesUnavailable.NoSharedMemory };
  assert.deepEqual([read, keptDownloads.state.value], [unavailable, unavailable]);
});

test("a lock request the browser rejects for another reason during a deletion ends the deletion and stops the line with that rejection", async (context) => {
  pageWithStoredFiles(context);
  provideLocksRejectingWith(context, WebLocksError.InvalidState);
  const refusal = lockRefusal(WebLocksError.InvalidState);
  const keptDownloads = useKeptDownloads();
  await assert.rejects(
    keptDownloads.remove(),
    (failure) => failure instanceof DOMException && failure.name === refusal.name && failure.message === refusal.message,
  );
  assert.deepEqual(
    [keptDownloads.deleting.value, keptDownloads.state.value],
    [
      false,
      {
        kind: KeptDownloadsStateKind.Stopped,
        cause: { kind: ThrownCauseKind.Error, error: { name: refusal.name, message: refusal.message } },
      },
    ],
  );
});

test("the state reports deleting until the deletion ends, with the size listed right before it, then the size deleted", async (context) => {
  pageWithStoredFiles(context);
  await keepZip(300);
  const keptDownloads = useKeptDownloads();
  await keptDownloads.read();
  await keepZip(500);
  const shown = statesShownBy(keptDownloads);
  const blocking: boolean[] = [];
  watch(keptDownloads.deleting, (deleting) => blocking.push(deleting), { flush: "sync" });
  await keptDownloads.remove();
  assert.deepEqual(shown, [
    { kind: KeptDownloadsStateKind.DeletingSized, size: 300 },
    { kind: KeptDownloadsStateKind.DeletingSized, size: 500 },
    { kind: KeptDownloadsStateKind.DeletedSized, size: 500 },
  ]);
  assert.deepEqual(blocking, [true, false]);
});

test("files that another tab removed before the deletion lists them show as deleted without a size", async (context) => {
  const files = pageWithStoredFiles(context);
  const zip = await keepZip(300);
  const keptDownloads = useKeptDownloads();
  await keptDownloads.read();
  const [packageFolder] = (await files.root.resolve(zip)) ?? [];
  assert.ok(packageFolder !== undefined);
  await files.root.removeEntry(packageFolder, { recursive: true });
  await keptDownloads.remove();
  assert.deepEqual(keptDownloads.state.value, { kind: KeptDownloadsStateKind.DeletedUnsized });
});

test("a deletion that leaves the zip shows the failure with what is left, and offers to delete again", async (context) => {
  pageWithStoredFiles(context);
  const zip = await keepZip(4);
  const keptDownloads = useKeptDownloads();
  await keptDownloads.read();
  assert.ok(zip.createSyncAccessHandle !== undefined);
  const open = await zip.createSyncAccessHandle();
  await keptDownloads.remove();
  open.close();
  const failed = keptDownloads.state.value;
  assert.ok(failed.kind === KeptDownloadsStateKind.DeleteFailedSized);
  assert.deepEqual([failed.error.name, failed.left], [BrowserFileSystemError.NoModificationAllowed, 4]);
  await keptDownloads.remove();
  assert.deepEqual(keptDownloads.state.value, { kind: KeptDownloadsStateKind.DeletedSized, size: 4 });
});

test("a read still running when the deletion starts never replaces the deletion's states", async (context) => {
  pageWithStoredFiles(context);
  await keepZip(300);
  const keptDownloads = useKeptDownloads();
  const shown = statesShownBy(keptDownloads);
  const reading = keptDownloads.read();
  await keptDownloads.remove();
  await reading;
  assert.deepEqual(shown, [
    { kind: KeptDownloadsStateKind.DeletingUnsized },
    { kind: KeptDownloadsStateKind.DeletingSized, size: 300 },
    { kind: KeptDownloadsStateKind.DeletedSized, size: 300 },
  ]);
});

test("a read asked for during a deletion runs after it and shows what is left then", async (context) => {
  pageWithStoredFiles(context);
  await keepZip(300);
  const keptDownloads = useKeptDownloads();
  await keptDownloads.read();
  const shown = statesShownBy(keptDownloads);
  const removing = keptDownloads.remove();
  await keptDownloads.read();
  await removing;
  assert.deepEqual(shown, [
    { kind: KeptDownloadsStateKind.DeletingSized, size: 300 },
    { kind: KeptDownloadsStateKind.None },
  ]);
});
