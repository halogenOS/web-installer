// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  OriginPrivateFiles,
  ROOMY_QUOTA,
  fileUnlocked,
  readStoredFile,
  writeStoredFile,
} from "../browser_doubles/origin_private_files.ts";
import { CompressionEngineDouble, compressionWorkerPort } from "../engine_doubles/compression_worker_double.ts";
import { ChunkOperationKind } from "../wasm/contract.ts";
import { CompressionPorts } from "./compression_ports.ts";
import { WorkerPackagePage } from "./worker_package_page.ts";

const STORED = new Uint8Array([9, 9, 9]);

interface PackageSetup {
  quota?: number;
  compressionPorts?: MessagePort[];
}

interface PackageOnFile {
  page: WorkerPackagePage;
  folder: FileSystemDirectoryHandle;
  file: FileSystemFileHandle;
}

// The file holds STORED before the package starts.
async function packageOnFile({ quota = ROOMY_QUOTA, compressionPorts = [] }: PackageSetup = {}): Promise<PackageOnFile> {
  const folder = new OriginPrivateFiles(quota).root;
  const file = await folder.getFileHandle("package.zip", { create: true });
  await writeStoredFile(file, STORED);
  const page = new WorkerPackagePage(
    { filesPicked: () => Promise.resolve([]), pauseBeforeRetry: () => undefined, post: () => undefined },
    await file.createWritable(),
    undefined,
    new CompressionPorts(compressionPorts),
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

test("an aborted package leaves the file as it was and releases the lock on it", async () => {
  const { page, folder, file } = await packageOnFile();
  await page.writePackage(new Uint8Array([1, 2]));
  await page.abortPackage();
  assert.deepEqual(await readStoredFile(folder, "package.zip"), STORED);
  await fileUnlocked(file);
});

test("a package larger than the room left in storage fails to write and releases the lock on the file", async () => {
  const { page, folder, file } = await packageOnFile({ quota: STORED.length + 2 });
  await page.writePackage(new Uint8Array([1, 2]));
  await assert.rejects(
    page.writePackage(new Uint8Array([3])),
    (failure) => failure instanceof DOMException && failure.name === "QuotaExceededError",
  );
  assert.deepEqual(await readStoredFile(folder, "package.zip"), STORED);
  await fileUnlocked(file);
});

test("the package has one compressor for each compression port, and the compressors compress chunks on those ports", async (context) => {
  const engine = new CompressionEngineDouble();
  const compressionPorts = [compressionWorkerPort(context, engine), compressionWorkerPort(context, engine)];
  const { page } = await packageOnFile({ compressionPorts });
  assert.equal(page.chunkCompressors(), 2);
  assert.deepEqual(await page.compressChunk(ChunkOperationKind.ReplaceXz, new Uint8Array([1, 2, 3])), new Uint8Array([3, 2, 1]));
  assert.deepEqual(engine.compressedKinds, [ChunkOperationKind.ReplaceXz]);
});
