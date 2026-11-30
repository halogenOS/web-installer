// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { deployedCommitOf } from "./deployed_commit.ts";

test("a build without a commit revision shows no commit", () => {
  assert.deepEqual([deployedCommitOf(undefined), deployedCommitOf("")], [undefined, undefined]);
});

test("a build from a commit shows its abbreviated revision", () => {
  assert.deepEqual([deployedCommitOf("66a2285"), deployedCommitOf("66a22851f0")], ["66a2285", "66a22851f0"]);
});

test("a build from a tree with uncommitted changes shows the revision marked dirty", () => {
  assert.equal(deployedCommitOf("66a2285-dirty"), "66a2285-dirty");
});

test("a value that is no abbreviated revision stops the build", () => {
  for (const revision of ["unknown", "dev", "66a228", "66A2285", " 66a2285", "66a2285-modified"]) {
    assert.throws(() => deployedCommitOf(revision), /not an abbreviated git commit revision/);
  }
});
