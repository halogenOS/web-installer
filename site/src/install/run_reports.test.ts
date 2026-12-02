// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { RELEASE_BUILD } from "../engine_doubles/contract_fixtures.ts";
import {
  BuildStepKind,
  CheckVerdict,
  PhoneAnswer,
  PhoneCheckKind,
  PhoneMode,
  RefusalNextStepKind,
  Stage,
  UserspaceReadingKind,
} from "../wasm/contract_constants.ts";
import type { InstallPlan, RefusalFailure } from "../wasm/contract.ts";
import { emptyReports, recordProgress, ZipProgress, zipStateOf } from "./run_reports.ts";

const PLAN: InstallPlan = {
  device: "guacamole",
  build: RELEASE_BUILD,
  shipped: ["abl", "boot"],
  built: ["vendor"],
  withStockFiles: [],
  sources: [],
  stockFiles: [],
  install: [],
  erasesOnWipe: false,
};

const REFUSAL: RefusalFailure = {
  cause: "The bootloader is locked.",
  nextStep: { kind: RefusalNextStepKind.Text, text: "Unlock it." },
};

test("a refused phone leaves none of its checks behind", () => {
  const reports = emptyReports();
  recordProgress(reports, {
    stage: Stage.PhoneChecked,
    verdict: CheckVerdict.Failed,
    reading: { check: PhoneCheckKind.Bootloader, unlocked: PhoneAnswer.No },
  });
  recordProgress(reports, { stage: Stage.PhoneRefused, failure: REFUSAL, phoneMayShowInstallResult: false });
  assert.deepEqual(reports.phoneChecks, []);
});

test("a restart of the phone is recorded with its mode until the phone reports a check", () => {
  const reports = emptyReports();
  recordProgress(reports, { stage: Stage.PhoneRestarting, into: PhoneMode.Fastbootd });
  assert.equal(reports.restarting, PhoneMode.Fastbootd);
  recordProgress(reports, {
    stage: Stage.PhoneChecked,
    verdict: CheckVerdict.Passed,
    reading: { check: PhoneCheckKind.Fastbootd, isUserspace: { kind: UserspaceReadingKind.Yes } },
  });
  assert.equal(reports.restarting, undefined);
});

test("a restart of the phone ends when the run refuses the phone", () => {
  const reports = emptyReports();
  recordProgress(reports, { stage: Stage.PhoneRestarting, into: PhoneMode.FastbootMode });
  assert.equal(reports.restarting, PhoneMode.FastbootMode);
  recordProgress(reports, { stage: Stage.PhoneRefused, failure: REFUSAL, phoneMayShowInstallResult: false });
  assert.equal(reports.restarting, undefined);
});

test("the zip keeps the row of the image it waits for until that wait ends, beside the amount written", () => {
  const reports = emptyReports();
  recordProgress(reports, { stage: Stage.WritingPackage, done: 1, total: 4 });
  recordProgress(reports, {
    stage: Stage.Waiting,
    step: { kind: BuildStepKind.Zip },
    awaited: { kind: BuildStepKind.Image, partition: "odm" },
  });
  assert.deepEqual(reports.packageAwaited, { kind: BuildStepKind.Image, partition: "odm" });
  assert.deepEqual(reports.packageWritten, { done: 1, total: 4 });
  recordProgress(reports, { stage: Stage.Waiting, step: { kind: BuildStepKind.Zip }, awaited: undefined });
  assert.equal(reports.packageAwaited, undefined);
});

test("the amount of the zip sent to the phone is recorded", () => {
  const reports = emptyReports();
  recordProgress(reports, { stage: Stage.SendingPackage, done: 3, total: 4 });
  assert.deepEqual(reports.packageSent, { done: 3, total: 4 });
});

test("a wait for an image that comes ready-made or from the stock firmware shows the row of the ready-made images", () => {
  const reports = emptyReports();
  recordProgress(reports, { stage: Stage.ReleaseRead, ...PLAN });
  recordProgress(reports, {
    stage: Stage.Waiting,
    step: { kind: BuildStepKind.Zip },
    awaited: { kind: BuildStepKind.Image, partition: "abl" },
  });
  assert.deepEqual(reports.packageAwaited, { kind: BuildStepKind.ReadyMadeImages });
  recordProgress(reports, {
    stage: Stage.Waiting,
    step: { kind: BuildStepKind.Zip },
    awaited: { kind: BuildStepKind.Image, partition: "vendor" },
  });
  assert.deepEqual(reports.packageAwaited, { kind: BuildStepKind.Image, partition: "vendor" });
});

test("the download and the read of the stock files of an image each keep their own last report", () => {
  const reports = emptyReports();
  recordProgress(reports, { stage: Stage.FetchingFiles, partition: "vendor", done: 1, total: 4 });
  recordProgress(reports, { stage: Stage.SeekingStockFiles, partition: "vendor", walked: 8 });
  recordProgress(reports, { stage: Stage.FetchingFiles, partition: "vendor", done: 2, total: 4 });
  recordProgress(reports, { stage: Stage.ReadingStockFiles, partition: "vendor", done: 1, total: 2 });
  assert.deepEqual(reports.images.vendor, {
    image: undefined,
    files: { stage: Stage.FetchingFiles, partition: "vendor", done: 2, total: 4 },
    stock: { stage: Stage.ReadingStockFiles, partition: "vendor", done: 1, total: 2 },
  });
});

test("a wait of an input of a build goes to that input, shown as the row of the step it waits for", () => {
  const reports = emptyReports();
  recordProgress(reports, { stage: Stage.ReleaseRead, ...PLAN });
  recordProgress(reports, {
    stage: Stage.Waiting,
    step: { kind: BuildStepKind.StockFiles, partition: "vendor" },
    awaited: { kind: BuildStepKind.StockFirmware },
  });
  recordProgress(reports, {
    stage: Stage.Waiting,
    step: { kind: BuildStepKind.ImageFiles, partition: "vendor" },
    awaited: { kind: BuildStepKind.ReleaseFiles },
  });
  assert.deepEqual(reports.images.vendor, {
    image: undefined,
    files: { stage: Stage.Waiting, awaited: { kind: BuildStepKind.ReleaseFiles } },
    stock: { stage: Stage.Waiting, awaited: { kind: BuildStepKind.StockFirmware } },
  });
});

test("an image that waits for its own inputs records no wait, and one that waits for the input of another image names that image", () => {
  const reports = emptyReports();
  recordProgress(reports, { stage: Stage.ReleaseRead, ...PLAN });
  const vendorStep = { kind: BuildStepKind.Image, partition: "vendor" } as const;
  recordProgress(reports, {
    stage: Stage.Waiting,
    step: vendorStep,
    awaited: { kind: BuildStepKind.StockFiles, partition: "vendor" },
  });
  assert.equal(reports.images.vendor?.image, undefined);
  recordProgress(reports, {
    stage: Stage.Waiting,
    step: vendorStep,
    awaited: { kind: BuildStepKind.ImageFiles, partition: "odm" },
  });
  assert.deepEqual(reports.images.vendor?.image, {
    stage: Stage.Waiting,
    awaited: { kind: BuildStepKind.Image, partition: "odm" },
  });
});

test("the zip waits until a first amount is written, writes beside its wait, and is saved once the run saved it", () => {
  const reports = emptyReports();
  const awaited = { kind: BuildStepKind.Image, partition: "vendor" } as const;
  recordProgress(reports, { stage: Stage.Waiting, step: { kind: BuildStepKind.Zip }, awaited });
  assert.deepEqual(zipStateOf(reports), { kind: ZipProgress.Waiting, awaited });
  recordProgress(reports, { stage: Stage.WritingPackage, done: 1, total: 4 });
  assert.deepEqual(zipStateOf(reports), { kind: ZipProgress.Writing, written: { done: 1, total: 4 }, awaited });
  recordProgress(reports, { stage: Stage.PackageSaved, filesKept: undefined });
  assert.deepEqual(zipStateOf(reports), { kind: ZipProgress.Saved });
});
