// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { BytesFile, provideFileReaderSync } from "../browser_doubles/file_reader_sync.ts";
import { WebIdlError, isWebIdlError } from "../browser_errors/web_idl_error.ts";
import { PickedFile } from "./picked_file.ts";

const STOCK = new BytesFile(new Uint8Array([5, 6, 7, 8, 9]), "stock.zip");

test("a picked file has the size of the file and reads the bytes of each range", (context) => {
  provideFileReaderSync(context);
  const file = new PickedFile(STOCK);
  assert.equal(file.size(), 5);
  assert.deepEqual(file.read(1, 3), new Uint8Array([6, 7, 8]));
  assert.deepEqual(file.read(4, 1), new Uint8Array([9]));
});

test("a read past the end of a picked file fails as not readable", (context) => {
  provideFileReaderSync(context);
  assert.throws(
    () => new PickedFile(STOCK).read(3, 4),
    (failure) => isWebIdlError(failure, WebIdlError.NotReadable),
  );
});
