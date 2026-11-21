// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { loadOnce } from "./load_once.ts";

test("every call gets the first load", async () => {
  let loads = 0;
  const load = loadOnce(() => Promise.resolve((loads += 1)));
  assert.deepEqual(await Promise.all([load(), load()]), [1, 1]);
  assert.equal(await load(), 1);
  assert.equal(loads, 1);
});

test("a call after a failed load loads again", async () => {
  const thrown = new Error("The engine file cannot be fetched.");
  const results = [Promise.reject(thrown), Promise.resolve("loaded")];
  const load = loadOnce(() => results.shift() ?? Promise.reject(new Error("The test loads only twice.")));
  await assert.rejects(load(), thrown);
  assert.equal(await load(), "loaded");
  assert.equal(await load(), "loaded");
});
