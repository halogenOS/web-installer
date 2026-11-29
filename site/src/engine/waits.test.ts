// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { failWhenIdle, waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { BrowserWebIdlError } from "../browser_doubles/web_idl_error.ts";
import { Waits } from "./waits.ts";

const NEVER_ABORTED = new AbortController().signal;

test("every wait begun before a value comes ends with that value", async () => {
  const waits = new Waits<string>();
  const first = waits.next(NEVER_ABORTED);
  const second = waits.next(NEVER_ABORTED);
  waits.deliver("pixel");
  assert.deepEqual(await Promise.all([first, second]), ["pixel", "pixel"]);
});

test("a wait begun after values came ends with the latest one, and the wait after it with the next value", async () => {
  const waits = new Waits<string>();
  waits.deliver("older");
  waits.deliver("latest");
  assert.equal(await waits.next(NEVER_ABORTED), "latest");
  let ended: string | undefined;
  void waits.next(NEVER_ABORTED).then((value) => {
    ended = value;
  });
  await waitForEventLoopTurn();
  assert.equal(ended, undefined);
  waits.deliver("next");
  await waitForEventLoopTurn();
  assert.equal(ended, "next");
});

test("a wait whose signal aborts rejects, and the value that comes after goes to the next wait", async () => {
  const waits = new Waits<string>();
  const choiceGivenUp = new AbortController();
  const givenUp = waits.next(choiceGivenUp.signal);
  choiceGivenUp.abort();
  await assert.rejects(failWhenIdle(givenUp), { name: BrowserWebIdlError.Abort });
  waits.deliver("pixel");
  assert.equal(await waits.next(NEVER_ABORTED), "pixel");
});

test("a wait on a signal aborted before it begins rejects and leaves every value to the next wait", async () => {
  const waits = new Waits<string>();
  waits.deliver("kept");
  await assert.rejects(waits.next(AbortSignal.abort()), { name: BrowserWebIdlError.Abort });
  assert.equal(await waits.next(NEVER_ABORTED), "kept");
  await assert.rejects(waits.next(AbortSignal.abort()), { name: BrowserWebIdlError.Abort });
  waits.deliver("later");
  assert.equal(await waits.next(NEVER_ABORTED), "later");
});

test("a value delivered to the running waits ends them and is not kept for a later wait", async () => {
  const waits = new Waits<string>();
  waits.deliverToRunningWaits("dropped");
  const running = waits.next(NEVER_ABORTED);
  waits.deliverToRunningWaits("pixel");
  assert.equal(await running, "pixel");
  let ended: string | undefined;
  void waits.next(NEVER_ABORTED).then((value) => {
    ended = value;
  });
  await waitForEventLoopTurn();
  assert.equal(ended, undefined);
});
