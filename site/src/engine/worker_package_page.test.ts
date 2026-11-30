// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  BrowserFileSystemError,
  OriginPrivateFiles,
  ROOMY_QUOTA,
  fileUnlocked,
  isBrowserFileSystemError,
  readStoredFile,
  writeStoredFile,
} from "../browser_doubles/origin_private_files.ts";
import { CpuEngineDouble, cpuWorkerPort } from "../engine_doubles/cpu_worker_double.ts";
import { ReaderRecordDouble } from "../engine_doubles/reader_record_double.ts";
import { servedStoredFiles } from "../engine_doubles/served_stored_files.ts";
import { ChunkOperationKind } from "../wasm/contract_constants.ts";
import { WorkerPackagePage } from "./worker_package_page.ts";

const STORED = new Uint8Array([9, 9, 9]);

interface PackageSetup {
  quota?: number;
  cpuPorts?: MessagePort[];
}

interface PackageOnFile {
  page: WorkerPackagePage;
  folder: FileSystemDirectoryHandle;
  file: FileSystemFileHandle;
}

// The file holds STORED before the package starts.
async function packageOnFile({ quota = ROOMY_QUOTA, cpuPorts = [] }: PackageSetup = {}): Promise<PackageOnFile> {
  const folder = new OriginPrivateFiles(quota).root;
  const file = await folder.getFileHandle("package.zip", { create: true });
  await writeStoredFile(file, STORED);
  const page = new WorkerPackagePage(
    {
      filesPicked: () => Promise.resolve([]),
      pauseBeforeRetry: () => undefined,
      post: () => undefined,
      cpuPorts,
      readerRecord: new ReaderRecordDouble(),
      storedFiles: servedStoredFiles(),
    },
    await file.createWritable(),
    undefined,
    undefined,
  );
  return { page, folder, file };
}

test("the written package replaces the file once it is closed", async () => {
  const { page, folder } = await packageOnFile();
  await page.writePackage(new Uint8Array([1, 2]));
  await page.writePackage(new Uint8Array([3]));
  assert.deepEqual(await readStoredFile(folder, "package.zip"), STORED);
  await page.closePackage();
  assert.deepEqual(await readStoredFile(folder, "package.zip"), new Uint8Array([1, 2, 3]));
});

test("a package larger than the room left in storage fails to write and releases the lock on the file", async () => {
  const { page, folder, file } = await packageOnFile({ quota: STORED.length + 2 });
  await page.writePackage(new Uint8Array([1, 2]));
  await assert.rejects(
    page.writePackage(new Uint8Array([3])),
    (failure) => isBrowserFileSystemError(failure, BrowserFileSystemError.QuotaExceeded),
  );
  assert.deepEqual(await readStoredFile(folder, "package.zip"), STORED);
  await fileUnlocked(file);
});

test("the package has one compressor for each processor port, and the compressors compress chunks on those ports", async (context) => {
  const engine = new CpuEngineDouble();
  const cpuPorts = [cpuWorkerPort(context, engine), cpuWorkerPort(context, engine)];
  const { page } = await packageOnFile({ cpuPorts });
  assert.equal(page.chunkCompressors(), 2);
  assert.deepEqual(await page.compressChunk(ChunkOperationKind.ReplaceXz, new Uint8Array([1, 2, 3])), new Uint8Array([3, 2, 1]));
  assert.deepEqual(engine.compressedKinds, [ChunkOperationKind.ReplaceXz]);
});
