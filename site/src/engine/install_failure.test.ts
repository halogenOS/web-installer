// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { isInstallFailure, pageStopped } from "./install_failure.ts";

test("a stopped page is an install failure whose cause carries the report of the browser", () => {
  const failure = pageStopped("TypeError: The engine cannot read the page.");
  assert.equal(isInstallFailure(failure), true);
  assert.ok(failure.cause.includes("TypeError: The engine cannot read the page."), failure.cause);
});
