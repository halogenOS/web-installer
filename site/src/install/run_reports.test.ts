// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { RELEASE_BUILD } from "../engine_doubles/contract_fixtures.ts";
import { Stage } from "../wasm/contract_constants.ts";
import type { InstallPlan } from "../wasm/contract.ts";
import { InstallStep } from "./install_steps.ts";
import { emptyReports, recordProgress, stepOfReports } from "./run_reports.ts";

const PLAN: InstallPlan = {
  device: "guacamole",
  build: RELEASE_BUILD,
  shipped: ["boot"],
  built: ["vendor"],
  sources: [],
  stockFiles: [],
  install: [],
};

test("the zip being written shows on the build step until every image is checked", () => {
  const reports = emptyReports(Stage.ReadingRelease);
  recordProgress(reports, { stage: Stage.ReleaseRead, ...PLAN });
  recordProgress(reports, { stage: Stage.FetchedImagesChecked });
  recordProgress(reports, { stage: Stage.WritingPackage, done: 1, total: 4 });
  assert.equal(stepOfReports(reports), InstallStep.Build);
  recordProgress(reports, { stage: Stage.ImageChecked, partition: "vendor" });
  recordProgress(reports, { stage: Stage.WritingPackage, done: 2, total: 4 });
  assert.equal(stepOfReports(reports), InstallStep.Save);
});
