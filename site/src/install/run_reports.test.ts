// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { RELEASE_BUILD } from "../engine_doubles/contract_fixtures.ts";
import { CheckVerdict, PhoneAnswer, PhoneCheckKind, Stage } from "../wasm/contract_constants.ts";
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

test("a refused phone leaves none of its checks behind", () => {
  const reports = emptyReports();
  recordProgress(reports, {
    stage: Stage.PhoneChecked,
    verdict: CheckVerdict.Failed,
    reading: { check: PhoneCheckKind.Bootloader, unlocked: PhoneAnswer.No },
  });
  recordProgress(reports, { stage: Stage.PhoneRefused, failure: { cause: "The bootloader is locked.", nextStep: "Unlock it." }, phoneMayShowInstallResult: false });
  assert.deepEqual(reports.phoneChecks, []);
});

test("the zip being written shows on the build step until every image is checked", () => {
  const reports = emptyReports();
  recordProgress(reports, { stage: Stage.ReleaseRead, ...PLAN });
  recordProgress(reports, { stage: Stage.FetchedImagesChecked });
  recordProgress(reports, { stage: Stage.WritingPackage, done: 1, total: 4 });
  assert.equal(stepOfReports(reports), InstallStep.Build);
  recordProgress(reports, { stage: Stage.ImageChecked, partition: "vendor" });
  recordProgress(reports, { stage: Stage.WritingPackage, done: 2, total: 4 });
  assert.equal(stepOfReports(reports), InstallStep.Save);
});

test("the zip sent to the phone shows on the install step, and a refused phone goes back to the phone step", () => {
  const reports = emptyReports();
  const failure = { cause: "The phone left.", nextStep: "Plug the phone in again." };
  recordProgress(reports, { stage: Stage.ReleaseRead, ...PLAN });
  recordProgress(reports, { stage: Stage.Connecting });
  recordProgress(reports, { stage: Stage.OpeningPhone });
  assert.equal(stepOfReports(reports), InstallStep.Phone);
  recordProgress(reports, { stage: Stage.SendingPackage, done: 3, total: 4 });
  assert.deepEqual([stepOfReports(reports), reports.packageSent], [InstallStep.Write, { done: 3, total: 4 }]);
  recordProgress(reports, { stage: Stage.PhoneRefused, failure, phoneMayShowInstallResult: true });
  assert.equal(stepOfReports(reports), InstallStep.Phone);
});
