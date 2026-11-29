// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { Waits } from "../engine/waits.ts";
import { AttemptLoad, BROWSER_CONNECTIONS_PER_HOST, RequestScheduler, type ScheduledWork } from "./request_scheduler.ts";

const RELEASE_HOST = "https://release.example";
const BLOB_HOST = "https://blobs.example";

function testClock(): { now: () => number; set: (milliseconds: number) => void } {
  let time = 0;
  return {
    now: () => time,
    set: (milliseconds) => {
      time = milliseconds;
    },
  };
}

function heldAttempt(load: AttemptLoad): {
  work: ScheduledWork<void>;
  started: () => boolean;
  endRequest: () => Promise<void>;
  finish: () => Promise<void>;
} {
  let started = false;
  const requestEnds = new Waits<() => void>();
  const finishes = new Waits<void>();
  const neverAborted = new AbortController().signal;
  return {
    work: async (end) => {
      started = true;
      requestEnds.deliver(end);
      await finishes.next(neverAborted);
      return { value: undefined, load };
    },
    started: () => started,
    endRequest: async () => {
      (await requestEnds.next(neverAborted))();
      await waitForEventLoopTurn();
    },
    finish: async () => {
      finishes.deliver();
      await waitForEventLoopTurn();
    },
  };
}

async function widenWindowOfAllHosts(scheduler: RequestScheduler, size: number): Promise<void> {
  const delivered: ScheduledWork<void> = async () => ({ value: undefined, load: AttemptLoad.Delivered });
  await Promise.all(
    Array.from({ length: 2 * size }, (_, filler) => scheduler.run(`https://filler${String(filler)}.example`, delivered)),
  );
}

function countStarted(attempts: { started: () => boolean }[]): number {
  return attempts.filter((attempt) => attempt.started()).length;
}

test("a host starts with as many attempts as a browser sends to one host, and a full window grows when its requests did not wait", async () => {
  const clock = testClock();
  const scheduler = new RequestScheduler(clock.now);
  await widenWindowOfAllHosts(scheduler, 3 * BROWSER_CONNECTIONS_PER_HOST);
  const attempts = Array.from({ length: 3 * BROWSER_CONNECTIONS_PER_HOST }, () => heldAttempt(AttemptLoad.Delivered));
  for (const attempt of attempts) void scheduler.run(RELEASE_HOST, attempt.work);
  await waitForEventLoopTurn();
  assert.equal(countStarted(attempts), BROWSER_CONNECTIONS_PER_HOST);
  clock.set(5);
  for (const attempt of attempts.slice(0, BROWSER_CONNECTIONS_PER_HOST)) await attempt.finish();
  assert.equal(countStarted(attempts), 2 * BROWSER_CONNECTIONS_PER_HOST + 1);
});

test("hosts take turns for free slots, so a request of a host joining later starts beside a long queue of another host", async () => {
  const scheduler = new RequestScheduler(testClock().now);
  const release = Array.from({ length: BROWSER_CONNECTIONS_PER_HOST + 2 }, () => heldAttempt(AttemptLoad.ReachedHost));
  const blobs = [1, 2].map(() => heldAttempt(AttemptLoad.ReachedHost));
  for (const attempt of release) void scheduler.run(RELEASE_HOST, attempt.work);
  for (const attempt of blobs) void scheduler.run(BLOB_HOST, attempt.work);
  await waitForEventLoopTurn();
  assert.equal(countStarted(release), BROWSER_CONNECTIONS_PER_HOST);
  assert.equal(countStarted(blobs), 0);
  const [later, last] = release.slice(BROWSER_CONNECTIONS_PER_HOST);
  await release[0]?.finish();
  assert.deepEqual([later?.started(), blobs[0]?.started()], [false, true]);
  await release[1]?.finish();
  assert.deepEqual([later?.started(), blobs[1]?.started()], [true, false]);
  await blobs[0]?.finish();
  assert.deepEqual([last?.started(), blobs[1]?.started()], [false, true]);
});

test("a refused attempt leaves the window of its host and the window of all hosts as they are", async () => {
  const fresh = new RequestScheduler(testClock().now);
  const filling = Array.from({ length: BROWSER_CONNECTIONS_PER_HOST }, () => heldAttempt(AttemptLoad.ReachedHost));
  const waiting = [1, 2].map(() => heldAttempt(AttemptLoad.Delivered));
  for (const attempt of filling) void fresh.run(BLOB_HOST, attempt.work);
  for (const attempt of waiting) void fresh.run(RELEASE_HOST, attempt.work);
  await waitForEventLoopTurn();
  await filling[0]?.finish();
  assert.deepEqual(waiting.map((attempt) => attempt.started()), [true, false]);
  const scheduler = new RequestScheduler(testClock().now);
  await widenWindowOfAllHosts(scheduler, 3 * BROWSER_CONNECTIONS_PER_HOST);
  const refused = Array.from({ length: 3 * BROWSER_CONNECTIONS_PER_HOST }, () => heldAttempt(AttemptLoad.ReachedHost));
  for (const attempt of refused) void scheduler.run(BLOB_HOST, attempt.work);
  await waitForEventLoopTurn();
  for (const attempt of refused.slice(0, BROWSER_CONNECTIONS_PER_HOST)) await attempt.finish();
  assert.equal(countStarted(refused), 2 * BROWSER_CONNECTIONS_PER_HOST);
});

test("a round whose requests waited shrinks the window by one", async () => {
  const clock = testClock();
  const scheduler = new RequestScheduler(clock.now);
  await widenWindowOfAllHosts(scheduler, 2 * BROWSER_CONNECTIONS_PER_HOST);
  const attempts = Array.from({ length: 2 * BROWSER_CONNECTIONS_PER_HOST }, () => heldAttempt(AttemptLoad.Delivered));
  for (const attempt of attempts) void scheduler.run(RELEASE_HOST, attempt.work);
  await waitForEventLoopTurn();
  clock.set(5);
  await attempts[0]?.finish();
  clock.set(20);
  for (const attempt of attempts.slice(1, BROWSER_CONNECTIONS_PER_HOST)) await attempt.finish();
  assert.equal(attempts.at(-1)?.started(), false);
  await attempts[BROWSER_CONNECTIONS_PER_HOST]?.finish();
  assert.equal(attempts.at(-1)?.started(), true);
});

test("failed requests that ran together halve the window once", async () => {
  const scheduler = new RequestScheduler(testClock().now);
  await widenWindowOfAllHosts(scheduler, 2 * BROWSER_CONNECTIONS_PER_HOST);
  const failing = Array.from({ length: BROWSER_CONNECTIONS_PER_HOST }, () => heldAttempt(AttemptLoad.RequestFailed));
  const waiting = Array.from({ length: BROWSER_CONNECTIONS_PER_HOST }, () => heldAttempt(AttemptLoad.Delivered));
  for (const attempt of [...failing, ...waiting]) void scheduler.run(RELEASE_HOST, attempt.work);
  await waitForEventLoopTurn();
  assert.equal(countStarted(failing), BROWSER_CONNECTIONS_PER_HOST);
  for (const attempt of failing) await attempt.finish();
  assert.equal(countStarted(waiting), BROWSER_CONNECTIONS_PER_HOST / 2);
});

async function runAgainstHost(capacity: number, requestTimes: number[]): Promise<number[]> {
  const clock = testClock();
  const scheduler = new RequestScheduler(clock.now);
  const queued: (() => void)[] = [];
  const answering: { at: number; answer: () => void }[] = [];
  const answerQueued = (): void => {
    for (let next = queued.shift(); next !== undefined; next = queued.shift()) {
      if (answering.length === capacity) {
        queued.unshift(next);
        return;
      }
      next();
    }
  };
  const runningAtStarts: number[] = [];
  let running = 0;
  for (const requestTime of requestTimes) {
    void scheduler.run(RELEASE_HOST, async (endRequest) => {
      running += 1;
      runningAtStarts.push(running);
      await new Promise<void>((answered) => {
        queued.push(() => answering.push({ at: clock.now() + requestTime, answer: answered }));
        answerQueued();
      });
      endRequest();
      running -= 1;
      return { value: undefined, load: AttemptLoad.Delivered };
    });
  }
  await waitForEventLoopTurn();
  for (let next = answering.shift(); next !== undefined; next = answering.shift()) {
    clock.set(next.at);
    next.answer();
    answerQueued();
    answering.sort((first, second) => first.at - second.at);
    await waitForEventLoopTurn();
  }
  return runningAtStarts;
}

test("the window of a host settles at the number of requests that the host answers at a time", async () => {
  const runningAtStarts = await runAgainstHost(6, Array.from({ length: 400 }, () => 10));
  const settled = runningAtStarts.slice(200);
  assert.ok(Math.min(...settled) >= 6, `${String(Math.min(...settled))} attempts ran`);
  assert.ok(Math.max(...settled) <= 8, `${String(Math.max(...settled))} attempts ran`);
});

test("one fast first request does not keep the window of a host small", async () => {
  const runningAtStarts = await runAgainstHost(6, [1, ...Array.from({ length: 400 }, () => 30)]);
  assert.ok(Math.max(...runningAtStarts.slice(200)) >= 6);
});
