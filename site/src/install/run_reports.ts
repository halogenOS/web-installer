// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { AwaitedFileStateKind, BuildStepKind, Stage } from "../wasm/contract_constants.ts";
import type {
  AskedGroupReport,
  InstallFailure,
  InstallPlan,
  PhoneCheck,
  PhoneMode,
  PickId,
  PlanStep,
  Progress,
  ShownPick,
} from "../wasm/contract.ts";
import { isRowOfImage, rowOfStep, type RowStep } from "./build_rows.ts";
import { InstallStep } from "./install_steps.ts";

export interface Amount {
  done: number;
  total: number;
}

export interface RowWait {
  stage: typeof Stage.Waiting;
  awaited: RowStep | undefined;
}

/** The reports of the image itself: the unpack of a stock image, the build, the check, or what it waits for. */
export type ImageReport =
  | Extract<
      Progress,
      { stage: typeof Stage.UnpackingStockImage | typeof Stage.Building | typeof Stage.ImageChecked }
    >
  | RowWait;

/** The reports of the download of the files from the sources of the release that a built image contains. */
export type ImageFilesReport = Extract<Progress, { stage: typeof Stage.FetchingFiles }> | RowWait;

/** The reports of the read of the stock files that a built image contains. */
export type StockFilesReport =
  | Extract<Progress, { stage: typeof Stage.SeekingStockFiles | typeof Stage.ReadingStockFiles }>
  | RowWait;

/** The last report of each part of the work on an image. */
export interface ImageReports {
  image: ImageReport | undefined;
  files: ImageFilesReport | undefined;
  stock: StockFilesReport | undefined;
}

export const NO_IMAGE_REPORTS: ImageReports = { image: undefined, files: undefined, stock: undefined };

export interface FileWait {
  groups: AskedGroupReport[];
  picks: ShownPick[];
  checked: Partial<Record<PickId, Amount>>;
}

export interface ChosenCount {
  chosen: number;
  total: number;
}

export function chosenOfAsked(groups: readonly AskedGroupReport[]): ChosenCount {
  const files = groups.flatMap((group) => group.files);
  return { chosen: files.filter((awaited) => awaited.state.kind === AwaitedFileStateKind.Chosen).length, total: files.length };
}

export function isAskOpen(fileWait: FileWait | undefined): fileWait is FileWait {
  if (fileWait === undefined) return false;
  const { chosen, total } = chosenOfAsked(fileWait.groups);
  return chosen < total;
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

export type InstallEnd = Omit<Extract<Progress, { stage: typeof Stage.Done }>, "stage">;

export interface StepReport {
  index: number;
  count: number;
  step: PlanStep;
}

export interface RunReports {
  stage: Stage;
  plan: InstallPlan | undefined;
  phoneChecks: PhoneCheck[];
  restarting: PhoneMode | undefined;
  fileWait: FileWait | undefined;
  stockFirmware: StockFirmwareReport | undefined;
  shipped: FetchedImagesReport | undefined;
  images: Partial<Record<string, ImageReports>>;
  step: StepReport | undefined;
  sent: Amount | undefined;
  packageWritten: Amount | undefined;
  packageAwaited: RowStep | undefined;
  end: InstallEnd | undefined;
  filesKept: InstallFailure | undefined;
  packageSent: Amount | undefined;
  failedAttempts: number | undefined;
  phoneMessages: string[];
}

export function emptyReports(): RunReports {
  return {
    stage: Stage.ReadingRelease,
    plan: undefined,
    phoneChecks: [],
    restarting: undefined,
    fileWait: undefined,
    stockFirmware: undefined,
    shipped: undefined,
    images: {},
    step: undefined,
    sent: undefined,
    packageWritten: undefined,
    packageAwaited: undefined,
    end: undefined,
    filesKept: undefined,
    packageSent: undefined,
    failedAttempts: undefined,
    phoneMessages: [],
  };
}

export type BuildReports = Pick<RunReports, "plan" | "shipped" | "stockFirmware" | "images">;

export function builtImagesChecked({ plan, images }: BuildReports): Amount | undefined {
  if (plan === undefined) return undefined;
  const checked = plan.built.filter((partition) => images[partition]?.image?.stage === Stage.ImageChecked);
  return { done: checked.length, total: plan.built.length };
}

export const ZipProgress = {
  Waiting: "waiting",
  Writing: "writing",
  Saved: "saved",
} as const;
export type ZipProgress = (typeof ZipProgress)[keyof typeof ZipProgress];

export type ZipState =
  | { kind: typeof ZipProgress.Waiting; awaited: RowStep | undefined }
  | { kind: typeof ZipProgress.Writing; written: Amount; awaited: RowStep | undefined }
  | { kind: typeof ZipProgress.Saved };

export function zipStateOf({ stage, packageWritten, packageAwaited }: RunReports): ZipState {
  if (stage === Stage.PackageSaved) return { kind: ZipProgress.Saved };
  if (packageWritten === undefined) return { kind: ZipProgress.Waiting, awaited: packageAwaited };
  return { kind: ZipProgress.Writing, written: packageWritten, awaited: packageAwaited };
}

export function phoneChecksOfStop(reports: RunReports, step: InstallStep): readonly PhoneCheck[] {
  return step === InstallStep.Phone ? reports.phoneChecks : [];
}

function rowWaitOf({ awaited }: StepWait, readyMadeImages: readonly string[]): RowWait | undefined {
  if (awaited === undefined) return { stage: Stage.Waiting, awaited };
  const row = rowOfStep(awaited, readyMadeImages);
  return row && { stage: Stage.Waiting, awaited: row };
}

function recordImageReport(reports: RunReports, partition: string, report: Partial<ImageReports>): void {
  reports.images[partition] = { ...NO_IMAGE_REPORTS, ...reports.images[partition], ...report };
}

/** The wait of the image itself, none while the image waits for its own inputs, whose rows show then. */
function imageWaitOf(partition: string, wait: RowWait): RowWait | undefined {
  return wait.awaited !== undefined && isRowOfImage(wait.awaited, partition) ? undefined : wait;
}

function recordWait(reports: RunReports, wait: StepWait): void {
  const shown = rowWaitOf(wait, reports.plan?.shipped ?? []);
  if (shown === undefined) return;
  switch (wait.step.kind) {
    case BuildStepKind.Image:
      recordImageReport(reports, wait.step.partition, { image: imageWaitOf(wait.step.partition, shown) });
      break;
    case BuildStepKind.ImageFiles:
      recordImageReport(reports, wait.step.partition, { files: shown });
      break;
    case BuildStepKind.StockFiles:
      recordImageReport(reports, wait.step.partition, { stock: shown });
      break;
    case BuildStepKind.ReadyMadeImages:
      reports.shipped = shown;
      break;
    case BuildStepKind.Zip:
      reports.packageAwaited = shown.awaited;
      break;
    case BuildStepKind.ReleaseFiles:
    case BuildStepKind.StockFirmware:
      break;
  }
}

function checksPickOffScreen(reports: RunReports, progress: Progress): boolean {
  return (
    progress.stage === Stage.CheckingPickedFile &&
    reports.fileWait?.picks.some(({ pick }) => pick === progress.pick) !== true
  );
}

export function recordProgress(reports: RunReports, progress: Progress): void {
  if (checksPickOffScreen(reports, progress)) return;
  reports.stage = progress.stage;
  reports.failedAttempts = undefined;
  switch (progress.stage) {
    case Stage.Connecting:
    case Stage.OpeningPhone:
    case Stage.Checking:
    case Stage.ReadingRelease:
    case Stage.PickedFilesAccepted:
      break;
    case Stage.PackageSaved:
    case Stage.SideloadEnded:
      reports.filesKept = progress.filesKept;
      break;
    case Stage.ReleaseRead: {
      const { device, build, shipped, built, withStockFiles, sources, stockFiles, install, erasesOnWipe } = progress;
      reports.plan = { device, build, shipped, built, withStockFiles, sources, stockFiles, install, erasesOnWipe };
      break;
    }
    case Stage.PhoneRestarting:
      reports.restarting = progress.into;
      break;
    case Stage.PhoneRefused:
      reports.phoneChecks = [];
      reports.restarting = undefined;
      break;
    case Stage.Done:
      reports.end = { rebootUnconfirmed: progress.rebootUnconfirmed, filesKept: progress.filesKept };
      break;
    case Stage.PhoneChecked:
      reports.phoneChecks.push({ verdict: progress.verdict, reading: progress.reading });
      reports.restarting = undefined;
      break;
    case Stage.ChoosingFiles:
      reports.fileWait = { groups: progress.groups, picks: progress.picks, checked: reports.fileWait?.checked ?? {} };
      break;
    case Stage.CheckingPickedFile:
      if (reports.fileWait !== undefined) {
        reports.fileWait.checked[progress.pick] = { done: progress.done, total: progress.total };
      }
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
    case Stage.Building:
    case Stage.ImageChecked:
      recordImageReport(reports, progress.partition, { image: progress });
      break;
    case Stage.FetchingFiles:
      recordImageReport(reports, progress.partition, { files: progress });
      break;
    case Stage.SeekingStockFiles:
    case Stage.ReadingStockFiles:
      recordImageReport(reports, progress.partition, { stock: progress });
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
    case Stage.SendingPackage:
      reports.packageSent = { done: progress.done, total: progress.total };
      break;
  }
}
