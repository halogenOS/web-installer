// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { HttpStatus, lostConnection, provideFetch, servedFile, statusReply } from "../browser_doubles/web_requests.ts";
import type { PauseBeforeRetry } from "../wasm/contract.ts";
import { canDownload, readByteByRange } from "./fetch.ts";
import { RequestScheduler } from "./request_scheduler.ts";

const FILE_HREF = "https://release.example/build/vendor.img";
const FILE = new Uint8Array([10, 11, 12, 13, 14, 15]);

const NO_PAUSE = (): undefined => undefined;

function scheduler(): RequestScheduler {
  return new RequestScheduler(() => 0);
}

test("a byte read by range is the byte at its offset that the host sends in a partial answer", async (context) => {
  const sent = provideFetch(context, servedFile(FILE));
  assert.equal(await readByteByRange(FILE_HREF, 3, NO_PAUSE, () => undefined, scheduler()), FILE[3]);
  assert.deepEqual(
    sent.map(({ href, headers }) => [href, headers.get("range")]),
    [[FILE_HREF, "bytes=3-3"]],
  );
});

test("a host that sends the whole file for a range gives no byte read by range", async (context) => {
  provideFetch(context, statusReply(HttpStatus.Ok));
  assert.equal(await readByteByRange(FILE_HREF, 0, NO_PAUSE, () => undefined, scheduler()), undefined);
});

test("a host that fails the range gives no byte read by range", async (context) => {
  provideFetch(context, statusReply(HttpStatus.NotFound));
  assert.equal(await readByteByRange(FILE_HREF, 0, NO_PAUSE, () => undefined, scheduler()), undefined);
});

test("a file can be downloaded when the host answers with an ok status", async (context) => {
  provideFetch(context, servedFile(FILE));
  assert.equal(await canDownload(FILE_HREF, NO_PAUSE, () => undefined, scheduler()), true);
});

test("a file cannot be downloaded when the host answers with a failed status", async (context) => {
  provideFetch(context, statusReply(HttpStatus.NotFound));
  assert.equal(await canDownload(FILE_HREF, NO_PAUSE, () => undefined, scheduler()), false);
});

test("a check retries a lost connection after the pause given by the engine", async (context) => {
  let attempts = 0;
  provideFetch(context, (request) => {
    attempts += 1;
    return attempts <= 2 ? lostConnection(request) : servedFile(FILE)(request);
  });
  const retries: number[] = [];
  const pauseOnce: PauseBeforeRetry = (_failure, attempt) => (attempt === 1 ? 0 : undefined);
  assert.equal(await canDownload(FILE_HREF, pauseOnce, (failed) => retries.push(failed), scheduler()), true);
  assert.deepEqual(retries, [1]);
});
