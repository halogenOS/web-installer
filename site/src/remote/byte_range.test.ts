// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { contentRangeHeader, readContentRange } from "./byte_range.ts";

test("a Content-Range header reads back as the range it was built from, with or without the size", () => {
  const range = { offset: 3, length: 5 };
  assert.deepEqual(readContentRange(contentRangeHeader(range, 100)), range);
  assert.deepEqual(readContentRange("bytes 3-7/*"), range);
});

test("a Content-Range header without a satisfied range of bytes reads as no range", () => {
  for (const header of ["bytes */100", "bytes 7-3/100", "items 3-7/100", "bytes 3-7"]) {
    assert.equal(readContentRange(header), undefined, header);
  }
});
