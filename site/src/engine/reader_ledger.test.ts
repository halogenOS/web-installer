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
  ledger.jobEnded("first", 100, 0, 10);
  assert.ok(ledger.mayAdd());
  assert.deepEqual([ledger.isReader("first"), ledger.isReader("second"), ledger.readers()], [true, false, 1]);
});

test("readers join while each newest one raises the packed bytes per second of all readers", () => {
  const ledger = new ReaderLedger<string>(4);
  ledger.add("first", 0);
  ledger.jobEnded("first", 100, 0, 10);
  ledger.add("second", 10);
  ledger.jobEnded("second", 90, 10, 20);
  ledger.jobEnded("first", 90, 10, 20);
  assert.ok(ledger.mayAdd());
  ledger.add("third", 20);
  ledger.jobEnded("first", 40, 20, 30);
  ledger.jobEnded("second", 40, 20, 30);
  ledger.jobEnded("third", 10, 20, 30);
  assert.ok(!ledger.mayAdd());
  assert.equal(ledger.readers(), 3);
});

test("the rate of all readers counts only jobs that started after the newest reader joined", () => {
  const ledger = new ReaderLedger<string>(4);
  ledger.add("first", 0);
  ledger.jobEnded("first", 100, 0, 10);
  ledger.add("second", 15);
  ledger.jobEnded("first", 100, 10, 20);
  ledger.jobEnded("second", 10, 15, 25);
  assert.ok(!ledger.mayAdd());
  ledger.jobEnded("first", 100, 20, 30);
  assert.ok(ledger.mayAdd());
});

test("no more readers join after a newest one that left the packed bytes per second as they were", () => {
  const ledger = new ReaderLedger<string>(4);
  ledger.add("first", 0);
  ledger.jobEnded("first", 100, 0, 10);
  ledger.add("second", 10);
  ledger.jobEnded("first", 50, 10, 20);
  ledger.jobEnded("second", 50, 10, 20);
  assert.ok(!ledger.mayAdd());
});

test("a reader whose memory grow failed leaves, and no more readers join", () => {
  const ledger = new ReaderLedger<string>(4);
  ledger.add("first", 0);
  ledger.jobEnded("first", 100, 0, 10);
  ledger.add("second", 10);
  ledger.growFailed("second");
  ledger.jobEnded("first", 100, 10, 20);
  assert.deepEqual([ledger.isReader("second"), ledger.readers(), ledger.mayAdd()], [false, 1, false]);
});

test("no more readers join than the limit", () => {
  const ledger = new ReaderLedger<string>(1);
  ledger.add("first", 0);
  ledger.jobEnded("first", 100, 0, 10);
  assert.ok(!ledger.mayAdd());
});
