// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { AwaitedFileStateKind } from "../wasm/contract_constants.ts";
import { askedFileRow } from "./asked_file_row.ts";

test("an open or chosen file shows its state, whatever picks are under check", () => {
  const checked = { 0: { done: 1, total: 2 } };
  assert.deepEqual(askedFileRow({ kind: AwaitedFileStateKind.Open }, checked), { kind: AwaitedFileStateKind.Open });
  assert.deepEqual(askedFileRow({ kind: AwaitedFileStateKind.Chosen }, checked), { kind: AwaitedFileStateKind.Chosen });
});

test("a file under check shows the share of the slowest of its picks", () => {
  const checked = { 0: { done: 3, total: 4 }, 1: { done: 1, total: 4 }, 2: { done: 0, total: 4 } };
  assert.deepEqual(askedFileRow({ kind: AwaitedFileStateKind.Checking, picks: [0, 1] }, checked), {
    kind: AwaitedFileStateKind.Checking,
    slowestPickShare: 0.25,
  });
});

test("a pick that has not reported an amount yet counts as nothing checked", () => {
  const checked = { 0: { done: 3, total: 4 } };
  assert.deepEqual(askedFileRow({ kind: AwaitedFileStateKind.Checking, picks: [0, 1] }, checked), {
    kind: AwaitedFileStateKind.Checking,
    slowestPickShare: 0,
  });
});
