// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { blockSiteData } from "../browser_doubles/blocked_site_data.ts";
import { failWhenIdle } from "../browser_doubles/event_loop.ts";
import { ROOMY_QUOTA, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { WebLocksError, lockRefusal, provideLocksRejectingWith } from "../browser_doubles/web_locks.ts";
import { StorageRefusedError } from "./storage_refused_error.ts";
import { holdStoredFileHandles, runSessionAlone, runWithoutSession } from "./stored_file_locks.ts";

async function requestLocksEveryWayIn(
  isExpected: (failure: unknown) => boolean,
): Promise<{ failedAsExpected: boolean[]; ran: string[] }> {
  const ran: string[] = [];
  const failedAsExpected = await failWhenIdle(
    Promise.all(
      [
        runWithoutSession(() => {
          ran.push("work");
          return Promise.resolve();
        }),
        holdStoredFileHandles(),
        runSessionAlone(new AbortController().signal, () => {
          ran.push("start");
        }),
      ].map((request) => request.then(() => false, isExpected)),
    ),
  );
  return { failedAsExpected, ran };
}

test("a lock request in a browser that blocks the data of the site fails every way in with the refused storage, and runs nothing", async (context) => {
  blockSiteData(context, provideOriginPrivateFiles(context, ROOMY_QUOTA));
  const refusal = lockRefusal(WebLocksError.Security);
  const { failedAsExpected, ran } = await requestLocksEveryWayIn(
    (failure) =>
      failure instanceof StorageRefusedError &&
      failure.cause.name === refusal.name &&
      failure.cause.message === refusal.message,
  );
  assert.deepEqual([failedAsExpected, ran], [[true, true, true], []]);
});

test("a lock request that the browser rejects for another reason before the grant fails every way in with that rejection, and runs nothing", async (context) => {
  provideLocksRejectingWith(context, WebLocksError.InvalidState);
  const refusal = lockRefusal(WebLocksError.InvalidState);
  const { failedAsExpected, ran } = await requestLocksEveryWayIn(
    (failure) => failure instanceof DOMException && failure.name === refusal.name && failure.message === refusal.message,
  );
  assert.deepEqual([failedAsExpected, ran], [[true, true, true], []]);
});

test("an error of the work done while the locks are held stays that error, even one named like a refused lock request", async () => {
  const thrown = new DOMException("The browser refused the work.", WebLocksError.Security);
  await assert.rejects(
    runWithoutSession(() => Promise.reject(thrown)),
    (failure) => failure === thrown,
  );
});

test("a synchronous throw of the work done while the locks are held stays that error, even one named like a refused lock request", async () => {
  const thrown = new DOMException("The browser refused the work.", WebLocksError.Security);
  await assert.rejects(
    runWithoutSession(() => {
      throw thrown;
    }),
    (failure) => failure === thrown,
  );
});
