// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { ReaderLedger, readerLimit } from "./reader_ledger.ts";

test("a run reads with every worker, or with one fewer than a run that never ended had, and with one at least", () => {
  assert.equal(readerLimit(8, undefined), 8);
  assert.equal(readerLimit(8, 3), 2);
  assert.equal(readerLimit(8, 12), 8);
  assert.equal(readerLimit(8, 1), 1);
});

test("the first reader joins at once, and the next one only after the newest ended its first job", () => {
  const ledger = new ReaderLedger<string>(4);
  assert.ok(ledger.mayAdd());
  ledger.add("first", 0);
  assert.ok(!ledger.mayAdd());
  ledger.jobEnded("first", { packedBytes: 100, started: 0, ended: 10, heldMemory: 0 });
  assert.ok(ledger.mayAdd());
  assert.deepEqual([ledger.isReader("first"), ledger.isReader("second"), ledger.readers()], [true, false, 1]);
});

test("readers join while each newest one raises the packed bytes per second of all readers", () => {
  const ledger = new ReaderLedger<string>(4);
  ledger.add("first", 0);
  ledger.jobEnded("first", { packedBytes: 100, started: 0, ended: 10, heldMemory: 0 });
  ledger.add("second", 10);
  ledger.jobEnded("second", { packedBytes: 90, started: 10, ended: 20, heldMemory: 0 });
  ledger.jobEnded("first", { packedBytes: 90, started: 10, ended: 20, heldMemory: 0 });
  assert.ok(ledger.mayAdd());
  ledger.add("third", 20);
  ledger.jobEnded("first", { packedBytes: 40, started: 20, ended: 30, heldMemory: 0 });
  ledger.jobEnded("second", { packedBytes: 40, started: 20, ended: 30, heldMemory: 0 });
  ledger.jobEnded("third", { packedBytes: 10, started: 20, ended: 30, heldMemory: 0 });
  assert.ok(!ledger.mayAdd());
  assert.equal(ledger.readers(), 3);
});

test("the rate of all readers counts only jobs that started after the newest reader joined", () => {
  const ledger = new ReaderLedger<string>(4);
  ledger.add("first", 0);
  ledger.jobEnded("first", { packedBytes: 100, started: 0, ended: 10, heldMemory: 0 });
  ledger.add("second", 15);
  ledger.jobEnded("first", { packedBytes: 100, started: 10, ended: 20, heldMemory: 0 });
  ledger.jobEnded("second", { packedBytes: 10, started: 15, ended: 25, heldMemory: 0 });
  assert.ok(!ledger.mayAdd());
  ledger.jobEnded("first", { packedBytes: 100, started: 20, ended: 30, heldMemory: 0 });
  assert.ok(ledger.mayAdd());
});

test("no more readers join after a newest one that left the packed bytes per second as they were", () => {
  const ledger = new ReaderLedger<string>(4);
  ledger.add("first", 0);
  ledger.jobEnded("first", { packedBytes: 100, started: 0, ended: 10, heldMemory: 0 });
  ledger.add("second", 10);
  ledger.jobEnded("first", { packedBytes: 50, started: 10, ended: 20, heldMemory: 0 });
  ledger.jobEnded("second", { packedBytes: 50, started: 10, ended: 20, heldMemory: 0 });
  assert.ok(!ledger.mayAdd());
});

test("a reader whose memory grow failed leaves, and no more readers join", () => {
  const ledger = new ReaderLedger<string>(4);
  ledger.add("first", 0);
  ledger.jobEnded("first", { packedBytes: 100, started: 0, ended: 10, heldMemory: 0 });
  ledger.add("second", 10);
  ledger.growFailed("second");
  ledger.jobEnded("first", { packedBytes: 100, started: 10, ended: 20, heldMemory: 0 });
  assert.deepEqual([ledger.isReader("second"), ledger.readers(), ledger.mayAdd()], [false, 1, false]);
});

test("the readers run at once with one more where one may join, one at least, and fewer after a failed grow", () => {
  const ledger = new ReaderLedger<string>(4);
  assert.equal(ledger.readersAtOnce(), 1);
  ledger.add("first", 0);
  assert.equal(ledger.readersAtOnce(), 1);
  ledger.jobEnded("first", { packedBytes: 100, started: 0, ended: 10, heldMemory: 0 });
  assert.equal(ledger.readersAtOnce(), 2);
  ledger.add("second", 10);
  ledger.growFailed("second");
  assert.equal(ledger.readersAtOnce(), 1);
});

test("no more readers join than the limit", () => {
  const ledger = new ReaderLedger<string>(1);
  ledger.add("first", 0);
  ledger.jobEnded("first", { packedBytes: 100, started: 0, ended: 10, heldMemory: 0 });
  assert.ok(!ledger.mayAdd());
});

test("a joining reader grows to the most memory that a reader held after a job", () => {
  const ledger = new ReaderLedger<string>(4);
  assert.equal(ledger.largestReaderMemory(), 0);
  ledger.add("first", 0);
  ledger.jobEnded("first", { packedBytes: 100, started: 0, ended: 10, heldMemory: 500 });
  ledger.add("second", 10);
  ledger.jobEnded("second", { packedBytes: 100, started: 10, ended: 20, heldMemory: 300 });
  assert.equal(ledger.largestReaderMemory(), 500);
});
