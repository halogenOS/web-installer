// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { pageStoppedBy } from "./install_failure.ts";
import { thrownCauseOf } from "./reported_error.ts";
import { failureOfRunStop, runStopOf } from "./run_stop.ts";

test("a run stopped by a cause that is neither a failure nor refused storage shows the stopped page with the text of that cause", () => {
  const cause = new TypeError("The engine cannot read the page.");
  assert.deepEqual(failureOfRunStop(runStopOf(cause)), pageStoppedBy(thrownCauseOf(cause)));
});
