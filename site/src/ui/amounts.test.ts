// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { formatMegabytes, formatMegabytesOfUpTo, formatSize } from "./amounts.ts";

const BLOCK = { done: 802_654_379, total: 1_664_231_699 };

test("a total rounds to the nearest megabyte, not up, so one block reads the same in every text", () => {
  assert.equal(formatMegabytes(BLOCK), "803 of 1,664\u00a0MB");
  assert.equal(formatMegabytesOfUpTo(BLOCK), "803\u00a0MB of up to 1,664\u00a0MB");
});

test("a total under 10 MB keeps one decimal for both values", () => {
  assert.equal(formatMegabytes({ done: 1_250_000, total: 4_940_000 }), "1.3 of 4.9\u00a0MB");
});

test("a size rounds up to whole megabytes and keeps its number and unit on one line", () => {
  assert.equal(formatSize(11_627_400_001), "11,628\u00a0MB");
});
