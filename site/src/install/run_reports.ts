// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { BuildStepKind, Stage, type AskedFiles } from "../wasm/contract_constants.ts";
import type { AwaitedFile, InstallFailure, InstallPlan, PhoneCheck, Progress, Step } from "../wasm/contract.ts";
import { rowOfStep, type RowStep } from "./build_rows.ts";
import { InstallStep, STEP_OF_STAGE } from "./install_steps.ts";

export interface Amount {
  done: number;
  total: number;
}

export interface RowWait {
  stage: typeof Stage.Waiting;
  awaited: RowStep | undefined;
}

export type ImageReport =
  | Extract<
      Progress,
      {
        stage:
          | typeof Stage.UnpackingStockImage
          | typeof Stage.ReadingStockFiles
          | typeof Stage.FetchingFiles
          | typeof Stage.Building
          | typeof Stage.ImageChecked;
      }
    >
  | RowWait;

export interface PickedFilesCheck extends Amount {
  asked: AskedFiles;
}

export interface FileWait {
  asked: AskedFiles;
  files: AwaitedFile[];
  wrongPicks: InstallFailure[];
  filesSent: boolean;
}

export type FetchedImagesReport =
  | Extract<Progress, { stage: typeof Stage.FetchingImages | typeof Stage.FetchedImagesChecked }>
  | RowWait;

type StepWait = Extract<Progress, { stage: typeof Stage.Waiting }>;

export type StockFirmwareReport = Extract<
  Progress,
  {
    stage:
      | typeof Stage.FetchingStockFirmware
      | typeof Stage.StockFirmwareChecked
      | typeof Stage.StockFirmwareBlockChecked;
  }
>;

export interface StepReport {
  index: number;
  count: number;
  step: Step;
}

export interface RunReports {
  stage: Stage;
  plan: InstallPlan | undefined;
  phoneChecks: PhoneCheck[];
  fileWait: FileWait | undefined;
  pickedFilesChecked: PickedFilesCheck | undefined;
  stockFirmware: StockFirmwareReport | undefined;
  shipped: FetchedImagesReport | undefined;
  images: Partial<Record<string, ImageReport>>;
  step: StepReport | undefined;
  sent: Amount | undefined;
  packageWritten: Amount | undefined;
  failedAttempts: number | undefined;
  phoneMessages: string[];
}

export function emptyReports(stage: Stage): RunReports {
  return {
    stage,
    plan: undefined,
    phoneChecks: [],
    fileWait: undefined,
    pickedFilesChecked: undefined,
    stockFirmware: undefined,
    shipped: undefined,
    images: {},
    step: undefined,
    sent: undefined,
    packageWritten: undefined,
    failedAttempts: undefined,
    phoneMessages: [],
  };
}

function buildRowsChecked({ plan, images, shipped }: RunReports): boolean {
  if (plan === undefined) return false;
  const builtChecked = plan.built.every((partition) => images[partition]?.stage === Stage.ImageChecked);
  return builtChecked && (plan.shipped.length === 0 || shipped?.stage === Stage.FetchedImagesChecked);
}

export function stepOfReports(reports: RunReports): InstallStep {
  const step = STEP_OF_STAGE[reports.stage];
  return step === InstallStep.Save && !buildRowsChecked(reports) ? InstallStep.Build : step;
}

export function recordFilesSent(reports: RunReports): void {
  if (reports.fileWait !== undefined) reports.fileWait = { ...reports.fileWait, filesSent: true };
}

export function phoneChecksOfStop(reports: RunReports): readonly PhoneCheck[] {
  return STEP_OF_STAGE[reports.stage] === InstallStep.Phone ? reports.phoneChecks : [];
}

function rowWaitOf({ awaited }: StepWait): RowWait | undefined {
  if (awaited === undefined) return { stage: Stage.Waiting, awaited };
  const row = rowOfStep(awaited);
  return row && { stage: Stage.Waiting, awaited: row };
}

function recordWait(reports: RunReports, wait: StepWait): void {
  const shown = rowWaitOf(wait);
  if (shown === undefined) return;
  switch (wait.step.kind) {
    case BuildStepKind.Image:
      reports.images[wait.step.partition] = shown;
      break;
    case BuildStepKind.ReadyMadeImages:
      reports.shipped = shown;
      break;
    case BuildStepKind.ReleaseFiles:
    case BuildStepKind.StockFirmware:
    case BuildStepKind.SharedStoreRemoval:
    case BuildStepKind.Zip:
      break;
  }
}

export function recordProgress(reports: RunReports, progress: Progress): void {
  reports.stage = progress.stage;
  reports.failedAttempts = undefined;
  switch (progress.stage) {
    case Stage.Connecting:
    case Stage.Done:
    case Stage.ReadingRelease:
    case Stage.PackageSaved:
      break;
    case Stage.Checking:
    case Stage.ReleaseRead: {
      const { device, build, shipped, built, sources, stockFiles, install } = progress;
      reports.plan = { device, build, shipped, built, sources, stockFiles, install };
      break;
    }
    case Stage.PhoneChecked:
      reports.phoneChecks.push({ verdict: progress.verdict, reading: progress.reading });
      break;
    case Stage.ChoosingFiles:
      reports.fileWait = {
        asked: progress.asked,
        files: progress.files,
        wrongPicks: progress.wrongPicks,
        filesSent: false,
      };
      reports.pickedFilesChecked = undefined;
      break;
    case Stage.FilesPicked:
      reports.fileWait = undefined;
      break;
    case Stage.CheckingPickedFiles:
      reports.pickedFilesChecked = { asked: progress.asked, done: progress.done, total: progress.total };
      break;
    case Stage.PickedFilesAccepted:
      reports.pickedFilesChecked = undefined;
      break;
    case Stage.FetchingStockFirmware:
    case Stage.StockFirmwareChecked:
    case Stage.StockFirmwareBlockChecked:
      reports.stockFirmware = progress;
      break;
    case Stage.FetchingImages:
    case Stage.FetchedImagesChecked:
      reports.shipped = progress;
      break;
    case Stage.UnpackingStockImage:
    case Stage.ReadingStockFiles:
    case Stage.FetchingFiles:
    case Stage.Building:
    case Stage.ImageChecked:
      reports.images[progress.partition] = progress;
      break;
    case Stage.Waiting:
      recordWait(reports, progress);
      break;
    case Stage.Installing:
      reports.step = { index: progress.index, count: progress.count, step: progress.step };
      reports.sent = undefined;
      break;
    case Stage.Sending:
      reports.sent = { done: progress.done, total: progress.total };
      break;
    case Stage.WritingPackage:
      reports.packageWritten = { done: progress.done, total: progress.total };
      break;
  }
}
