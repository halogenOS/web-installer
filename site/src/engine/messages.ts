// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { isPhoneId, type PhoneId } from "../device/usb.ts";
import { FileChoice, type PackageFile } from "../store/package_file.ts";
import {
  AskedFiles,
  AwaitedFileStateKind,
  BlockEdge,
  BuildStepKind,
  CheckVerdict,
  PhoneAnswer,
  PhoneCheckKind,
  PhoneMode,
  PickStateKind,
  RefusalNextStepKind,
  Stage,
  UserspaceReadingKind,
} from "../wasm/contract_constants.ts";
import type { Progress } from "../wasm/contract.ts";
import { isInstallFailure } from "./install_failure.ts";
import { isRecord } from "./posted_record.ts";
import { readRunStop, type EngineRunStop } from "./run_stop.ts";

export const PageMessageKind = {
  Install: "install",
  PhoneChosen: "phone_chosen",
  PhoneNotBack: "phone_not_back",
  FilesPicked: "files_picked",
  SavePackage: "save_package",
  Sideload: "sideload",
  SideloadSavedPackage: "sideload_saved_package",
  Stop: "stop",
} as const;

export type PageMessage =
  | {
      kind: typeof PageMessageKind.Install;
      releaseTag: string;
      engine: WebAssembly.Module;
      cpuPorts: MessagePort[];
      storedFiles: MessagePort;
    }
  | { kind: typeof PageMessageKind.PhoneChosen; phone: PhoneId; ask: number }
  | { kind: typeof PageMessageKind.PhoneNotBack }
  | { kind: typeof PageMessageKind.FilesPicked; files: File[] }
  | {
      kind: typeof PageMessageKind.SavePackage;
      target: PackageFile;
      releaseTag: string;
      engine: WebAssembly.Module;
      cpuPorts: MessagePort[];
      storedFiles: MessagePort;
    }
  | {
      kind: typeof PageMessageKind.Sideload;
      releaseTag: string;
      engine: WebAssembly.Module;
      cpuPorts: MessagePort[];
      storedFiles: MessagePort;
    }
  | {
      kind: typeof PageMessageKind.SideloadSavedPackage;
      zip: File;
      engine: WebAssembly.Module;
      cpuPorts: MessagePort[];
      storedFiles: MessagePort;
    }
  | { kind: typeof PageMessageKind.Stop };

export const WorkerMessageKind = {
  Progress: "progress",
  PackageSaved: "package_saved",
  Retrying: "retrying",
  PhoneMessage: "phone_message",
  PhoneAskOpened: "phone_ask_opened",
  PhoneTaken: "phone_taken",
  PhoneAskGivenUp: "phone_ask_given_up",
  RunStopped: "run_stopped",
  Ended: "ended",
} as const;

export type SavedPackage = Extract<Progress, { stage: typeof Stage.PackageSaved }>;

export type WorkerMessage =
  | { kind: typeof WorkerMessageKind.Progress; progress: Progress }
  | { kind: typeof WorkerMessageKind.PackageSaved; progress: SavedPackage; storedZip: File | undefined }
  | { kind: typeof WorkerMessageKind.Retrying; failedAttempts: number }
  | { kind: typeof WorkerMessageKind.PhoneMessage; text: string }
  | { kind: typeof WorkerMessageKind.PhoneAskOpened; ask: number }
  | { kind: typeof WorkerMessageKind.PhoneTaken; ask: number }
  | { kind: typeof WorkerMessageKind.PhoneAskGivenUp; ask: number }
  | { kind: typeof WorkerMessageKind.RunStopped; stop: EngineRunStop }
  // The last message of the engine worker, after the stop of the page: from then on it asks no stored file.
  | { kind: typeof WorkerMessageKind.Ended };

// A worker throws it for a message that it cannot read, so the page handles it as a worker crash.
export class UnreadableMessageError extends Error {
  override name = "UnreadableMessageError";
}

function isWholeNumber(value: unknown): value is number {
  return Number.isInteger(value);
}

function hasNumbers(value: Record<string, unknown>, ...keys: string[]): boolean {
  return keys.every((key) => typeof value[key] === "number");
}

function hasTexts(value: Record<string, unknown>, ...keys: string[]): boolean {
  return keys.every((key) => typeof value[key] === "string");
}

function isListedFile(value: unknown): boolean {
  return (
    isRecord(value) &&
    hasTexts(value, "file_name", "address", "sha256") &&
    hasNumbers(value, "size")
  );
}

function isAskedFile(value: unknown): boolean {
  return isRecord(value) && hasTexts(value, "file_name", "address", "sha256", "shown_size");
}

function isFileList(value: unknown): value is File[] {
  return Array.isArray(value) && value.every((item) => item instanceof File);
}

function isPortList(value: unknown): value is MessagePort[] {
  return Array.isArray(value) && value.every((item) => item instanceof MessagePort);
}

function readPackageFile(value: unknown): PackageFile | undefined {
  if (!isRecord(value)) return undefined;
  const { kind, file, name } = value;
  if (kind === FileChoice.Chosen && file instanceof FileSystemFileHandle) return { kind, file };
  if (kind === FileChoice.Stored && typeof name === "string") return { kind, name };
  return undefined;
}

function isTextList(value: unknown): boolean {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

function isNonEmptyNumberList(value: unknown): boolean {
  return Array.isArray(value) && value.length > 0 && value.every((item) => typeof item === "number");
}

function isRecordList(value: unknown, check: (item: Record<string, unknown>) => boolean): boolean {
  return Array.isArray(value) && value.every((item) => isRecord(item) && check(item));
}

const BLOCK_EDGES: readonly unknown[] = Object.values(BlockEdge);

function isBlockDownload(value: Record<string, unknown>): boolean {
  return hasNumbers(value, "downloaded", "block") && BLOCK_EDGES.includes(value.readFrom);
}

function hasPlan(value: Record<string, unknown>): boolean {
  return (
    hasTexts(value, "device", "build") &&
    isTextList(value.shipped) &&
    isTextList(value.built) &&
    isTextList(value.withStockFiles) &&
    isRecordList(value.sources, (source) => hasTexts(source, "repository", "commit")) &&
    Array.isArray(value.stockFiles) &&
    value.stockFiles.every(isListedFile) &&
    isRecordList(value.install, (step) => hasTexts(step, "step")) &&
    typeof value.erasesOnWipe === "boolean"
  );
}

const BUILD_STEP_KINDS: readonly unknown[] = Object.values(BuildStepKind);
const IMAGE_WORK_KINDS: readonly unknown[] = [BuildStepKind.Image, BuildStepKind.ImageFiles, BuildStepKind.StockFiles];

function isBuildStep(value: unknown): boolean {
  return (
    isRecord(value) &&
    BUILD_STEP_KINDS.includes(value.kind) &&
    (!IMAGE_WORK_KINDS.includes(value.kind) || hasTexts(value, "partition"))
  );
}

const ASKED_FILES: readonly unknown[] = Object.values(AskedFiles);
const AWAITED_FILE_STATE_KINDS: readonly unknown[] = Object.values(AwaitedFileStateKind);

function isAwaitedFileStateKind(value: unknown): value is AwaitedFileStateKind {
  return AWAITED_FILE_STATE_KINDS.includes(value);
}

const AWAITED_FILE_STATE_FIELDS: Record<AwaitedFileStateKind, (state: Record<string, unknown>) => boolean> = {
  [AwaitedFileStateKind.Open]: () => true,
  [AwaitedFileStateKind.Checking]: (state) => isNonEmptyNumberList(state.picks),
  [AwaitedFileStateKind.Chosen]: () => true,
};

function isAwaitedFileState(state: unknown): boolean {
  return isRecord(state) && isAwaitedFileStateKind(state.kind) && AWAITED_FILE_STATE_FIELDS[state.kind](state);
}

function isAskedGroup(group: Record<string, unknown>): boolean {
  return (
    ASKED_FILES.includes(group.asked) &&
    isRecordList(group.files, (awaited) => isAskedFile(awaited.file) && isAwaitedFileState(awaited.state))
  );
}

const PICK_STATE_KINDS: readonly unknown[] = Object.values(PickStateKind);

function isPickStateKind(value: unknown): value is PickStateKind {
  return PICK_STATE_KINDS.includes(value);
}

const PICK_STATE_FIELDS: Record<PickStateKind, (state: Record<string, unknown>) => boolean> = {
  [PickStateKind.Checking]: () => true,
  [PickStateKind.Refused]: (state) => isInstallFailure(state.refusal),
};

function isShownPick(pick: Record<string, unknown>): boolean {
  const { state } = pick;
  return (
    hasNumbers(pick, "pick") &&
    hasTexts(pick, "name") &&
    isRecord(state) &&
    isPickStateKind(state.kind) &&
    PICK_STATE_FIELDS[state.kind](state)
  );
}

const CHECK_VERDICTS: readonly unknown[] = Object.values(CheckVerdict);
const PHONE_CHECK_KINDS: readonly unknown[] = Object.values(PhoneCheckKind);
const PHONE_ANSWERS: readonly unknown[] = Object.values(PhoneAnswer);

function isPhoneCheckKind(value: unknown): value is PhoneCheckKind {
  return PHONE_CHECK_KINDS.includes(value);
}

function isOptionalText(value: unknown): boolean {
  return value === undefined || typeof value === "string";
}

function isOptionalFailure(value: unknown): boolean {
  return value === undefined || isInstallFailure(value);
}

function isOptionalAnswer(value: unknown): boolean {
  return value === undefined || PHONE_ANSWERS.includes(value);
}

function isOptionalPartitionFit(value: unknown): boolean {
  return value === undefined || (isRecord(value) && hasNumbers(value, "fitting", "count"));
}

const USERSPACE_READING_KINDS: readonly unknown[] = Object.values(UserspaceReadingKind);

function isUserspaceReading(value: unknown): boolean {
  return (
    isRecord(value) &&
    USERSPACE_READING_KINDS.includes(value.kind) &&
    (value.kind !== UserspaceReadingKind.Reported || hasTexts(value, "value"))
  );
}

const PHONE_MODES: readonly unknown[] = Object.values(PhoneMode);
const REFUSAL_NEXT_STEP_KINDS: readonly unknown[] = Object.values(RefusalNextStepKind);

function isRefusalNextStep(value: unknown): boolean {
  return (
    isRecord(value) &&
    REFUSAL_NEXT_STEP_KINDS.includes(value.kind) &&
    (value.kind !== RefusalNextStepKind.Text || hasTexts(value, "text"))
  );
}

function isRefusalFailure(value: unknown): boolean {
  return isRecord(value) && hasTexts(value, "cause") && isRefusalNextStep(value.nextStep);
}

const PHONE_READING_FIELDS: Record<PhoneCheckKind, (reading: Record<string, unknown>) => boolean> = {
  [PhoneCheckKind.Model]: (reading) => isOptionalText(reading.product),
  [PhoneCheckKind.Bootloader]: (reading) => isOptionalAnswer(reading.unlocked),
  [PhoneCheckKind.Battery]: (reading) => isOptionalAnswer(reading.socOk),
  [PhoneCheckKind.Fastbootd]: (reading) => isUserspaceReading(reading.isUserspace),
  [PhoneCheckKind.Slot]: (reading) => isOptionalText(reading.currentSlot),
  [PhoneCheckKind.Partitions]: (reading) => isOptionalPartitionFit(reading.fit),
  [PhoneCheckKind.TransferSize]: (reading) =>
    reading.downloadLimit === undefined || typeof reading.downloadLimit === "number",
};

function isPhoneReading(value: unknown): boolean {
  return isRecord(value) && isPhoneCheckKind(value.check) && PHONE_READING_FIELDS[value.check](value);
}

const PROGRESS_FIELDS: Record<Stage, (value: Record<string, unknown>) => boolean> = {
  [Stage.Connecting]: () => true,
  [Stage.OpeningPhone]: () => true,
  [Stage.Checking]: () => true,
  [Stage.PhoneRestarting]: (value) => PHONE_MODES.includes(value.into),
  [Stage.PhoneChecked]: (value) => CHECK_VERDICTS.includes(value.verdict) && isPhoneReading(value.reading),
  [Stage.PhoneRefused]: (value) =>
    isRefusalFailure(value.failure) && typeof value.phoneMayShowInstallResult === "boolean",
  [Stage.ChoosingFiles]: (value) => isRecordList(value.groups, isAskedGroup) && isRecordList(value.picks, isShownPick),
  [Stage.CheckingPickedFile]: (value) => hasNumbers(value, "pick", "done", "total"),
  [Stage.PickedFilesAccepted]: () => true,
  [Stage.FetchingStockFirmware]: isBlockDownload,
  [Stage.StockFirmwareChecked]: () => true,
  [Stage.StockFirmwareBlockChecked]: isBlockDownload,
  [Stage.UnpackingStockImage]: (value) =>
    hasTexts(value, "partition") && hasNumbers(value, "done", "total"),
  [Stage.FetchingImages]: (value) => hasNumbers(value, "done", "total"),
  [Stage.FetchedImagesChecked]: () => true,
  [Stage.SeekingStockFiles]: (value) => hasTexts(value, "partition") && hasNumbers(value, "walked"),
  [Stage.ReadingStockFiles]: (value) =>
    hasTexts(value, "partition") && hasNumbers(value, "done", "total"),
  [Stage.FetchingFiles]: (value) =>
    hasTexts(value, "partition") && hasNumbers(value, "done", "total"),
  [Stage.Building]: (value) => hasTexts(value, "partition") && hasNumbers(value, "done", "total"),
  [Stage.ImageChecked]: (value) => hasTexts(value, "partition"),
  [Stage.Waiting]: (value) => isBuildStep(value.step) && (value.awaited === undefined || isBuildStep(value.awaited)),
  [Stage.Installing]: (value) =>
    hasNumbers(value, "index", "count") && isRecord(value.step) && hasTexts(value.step, "step"),
  [Stage.Sending]: (value) => hasNumbers(value, "done", "total"),
  [Stage.Done]: (value) => isOptionalText(value.rebootUnconfirmed) && isOptionalFailure(value.filesKept),
  [Stage.ReadingRelease]: () => true,
  [Stage.ReleaseRead]: hasPlan,
  [Stage.WritingPackage]: (value) => hasNumbers(value, "done", "total"),
  [Stage.PackageSaved]: (value) => isOptionalFailure(value.filesKept),
  [Stage.SendingPackage]: (value) => hasNumbers(value, "done", "total"),
  [Stage.SideloadEnded]: (value) => isOptionalFailure(value.filesKept),
};

const STAGES: readonly unknown[] = Object.values(Stage);

function isStage(value: unknown): value is Stage {
  return STAGES.includes(value);
}

export function isProgress(value: unknown): value is Progress {
  return isRecord(value) && isStage(value.stage) && PROGRESS_FIELDS[value.stage](value);
}

export function readWorkerMessage(data: unknown): WorkerMessage | undefined {
  if (!isRecord(data)) return undefined;
  const { kind, progress, storedZip, failedAttempts, text, ask, stop } = data;
  if (kind === WorkerMessageKind.Progress && isProgress(progress)) return { kind, progress };
  if (
    kind === WorkerMessageKind.PackageSaved &&
    isProgress(progress) &&
    progress.stage === Stage.PackageSaved &&
    (storedZip === undefined || storedZip instanceof File)
  ) {
    return { kind, progress, storedZip };
  }
  if (kind === WorkerMessageKind.Retrying && typeof failedAttempts === "number") {
    return { kind, failedAttempts };
  }
  if (kind === WorkerMessageKind.PhoneMessage && typeof text === "string") return { kind, text };
  if (kind === WorkerMessageKind.PhoneAskOpened && isWholeNumber(ask)) return { kind, ask };
  if (kind === WorkerMessageKind.PhoneTaken && isWholeNumber(ask)) return { kind, ask };
  if (kind === WorkerMessageKind.PhoneAskGivenUp && isWholeNumber(ask)) return { kind, ask };
  if (kind === WorkerMessageKind.Ended) return { kind };
  if (kind === WorkerMessageKind.RunStopped) {
    const read = readRunStop(stop);
    return read === undefined ? undefined : { kind, stop: read };
  }
  return undefined;
}

export function readPageMessage(data: unknown): PageMessage | undefined {
  if (!isRecord(data)) return undefined;
  const { kind, phone, ask, releaseTag, target, zip, files, engine, cpuPorts, storedFiles } = data;
  if (kind === PageMessageKind.Stop || kind === PageMessageKind.PhoneNotBack) return { kind };
  if (kind === PageMessageKind.FilesPicked && isFileList(files)) return { kind, files };
  const runInputs =
    engine instanceof WebAssembly.Module && isPortList(cpuPorts) && storedFiles instanceof MessagePort
      ? { engine, cpuPorts, storedFiles }
      : undefined;
  if (kind === PageMessageKind.SavePackage) {
    const packageFile = readPackageFile(target);
    if (packageFile === undefined || typeof releaseTag !== "string" || runInputs === undefined) return undefined;
    return { kind, target: packageFile, releaseTag, ...runInputs };
  }
  if (kind === PageMessageKind.Sideload && typeof releaseTag === "string" && runInputs !== undefined) {
    return { kind, releaseTag, ...runInputs };
  }
  if (kind === PageMessageKind.SideloadSavedPackage && zip instanceof File && runInputs !== undefined) {
    return { kind, zip, ...runInputs };
  }
  if (kind === PageMessageKind.Install && typeof releaseTag === "string" && runInputs !== undefined) {
    return { kind, releaseTag, ...runInputs };
  }
  if (kind === PageMessageKind.PhoneChosen && isPhoneId(phone) && isWholeNumber(ask)) return { kind, phone, ask };
  return undefined;
}
