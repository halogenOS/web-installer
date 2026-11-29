// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PhoneId } from "../device/usb.ts";
import type { ChunkOperationKind, TransferEnd, TransferFailureKind } from "./contract_constants.ts";
import type {
  CpuJob,
  CpuJobOutcome,
  DownloadTarget,
  JobWorkers,
  KeptFile,
  PhoneOpening,
  PhoneReopening,
  PickedPageFile,
  Progress,
  RangeDownloadTarget,
  StoredRange,
  Transfer,
  TransferFailure,
} from "./web_installer_wasm.js";

export type {
  AskedGroupReport,
  AttemptArrival,
  AwaitedFile,
  AwaitedFileState,
  BlockDownload,
  BuildStep,
  compressChunk,
  CpuFailure,
  CpuJob,
  CpuJobOutcome,
  DownloadTarget,
  growMemoryTo,
  heldMemory,
  InitOutput,
  install,
  InstallFailure,
  InstallPlan,
  JobWorkers,
  KeptFile,
  ListedRelease,
  listReleases,
  pauseBeforeRetry,
  PhoneCheck,
  PhoneOpening,
  PhoneMode,
  phoneProblemFailure,
  PhoneReading,
  PhoneReopening,
  PickedPageFile,
  PickId,
  PlanStep,
  Progress,
  RangeDownloadTarget,
  RefusalFailure,
  RefusalNextStep,
  ReleaseFetch,
  ReleasesToChoose,
  runCpuJob,
  saveDialogFailure,
  savePackage,
  ShownPick,
  sideloadPackage,
  sideloadSavedPackage,
  StoredRange,
  TransferFailure,
  UserspaceReading,
} from "./web_installer_wasm.js";

export interface PageFile {
  size(): number;
  read(offset: number, length: number): Uint8Array;
}

export interface PageSink {
  write(bytes: Uint8Array): number;
  flush(): void;
}

export interface PageLink {
  send(bytes: Uint8Array): Promise<void>;
  receive(limit: number): Promise<Uint8Array>;
}

export type PauseBeforeRetry = (failure: TransferFailure, attempt: number) => number | undefined;

export type FinalFailure = Exclude<TransferFailure, { kind: typeof TransferFailureKind.Connection }>;

export type TransferResult<T> =
  | Extract<Transfer<T>, { kind: typeof TransferEnd.Received }>
  | { kind: typeof TransferEnd.Failed; failure: FinalFailure };

export interface FileDigest {
  restart(): void;
  update(piece: Uint8Array): void;
  // How many bytes of the file the digest covers, which is where the file goes on.
  received(): number;
  free(): void;
}

export interface RangeArrival {
  take(piece: Uint8Array): number;
  free(): void;
}

export interface ReleaseSite {
  fetchReleases(): Promise<TransferResult<string>>;
  fetchReleaseManifest(release: bigint): Promise<TransferResult<string>>;
}

export interface StoragePage extends ReleaseSite {
  keepFiles(names: string[]): Promise<KeptFile[]>;
  createFile(name: string, size: number): Promise<void>;
  // Page storage removes a session file when the install session ends.
  createSessionFile(name: string, size: number): Promise<void>;
  // Writes each byte that the host sends at the place of the target that the digest has received up to, hands it to
  // the digest, and asks the host only for the bytes past that place. A digest that already covers the first bytes of
  // the target makes the download continue them.
  download(address: string, target: DownloadTarget, digest: FileDigest): Promise<TransferResult<number>>;
  downloadRange(
    address: string,
    target: RangeDownloadTarget,
    arrival: RangeArrival,
  ): Promise<TransferResult<StoredRange>>;
  file(name: string): PageFile;
  fileFrom(name: string, offset: number): PageSink;
  sealedFile(name: string): Promise<File>;
  readFile(file: File): PageFile;
  runOnCpu(
    job: CpuJob,
    workers: JobWorkers,
    signal: AbortSignal,
    report: (progress: Progress) => void,
  ): Promise<CpuJobOutcome>;
  stockReaders(): number;
  readByteByRange(address: string, offset: number): Promise<number | undefined>;
  canDownload(address: string): Promise<boolean>;
  pickedFiles(): Promise<PickedPageFile[]>;
  removeFile(name: string): Promise<void>;
  report(progress: Progress): void;
}

export type CpuPage = Pick<StoragePage, "readFile" | "report" | "file" | "fileFrom">;

// The run waits for the phone that the person chooses, reports that it opens it, then opens it.
export interface PhoneOpener {
  chosenPhone(): Promise<PhoneId>;
  openPhone(phone: PhoneId): Promise<PhoneOpening>;
}

export interface InstallPage extends StoragePage, PhoneOpener {
  reopenPhone(): Promise<PhoneReopening>;
  showPhoneMessage(text: string): void;
}

export interface CompressionPage extends StoragePage {
  chunkCompressors(): number;
  compressChunk(kind: ChunkOperationKind, chunk: Uint8Array<ArrayBuffer>): Promise<Uint8Array>;
}

export interface PackagePage extends CompressionPage {
  writePackage(bytes: Uint8Array<ArrayBuffer>): Promise<void>;
  closePackage(): Promise<void>;
  storedPackageName(): string | undefined;
}

// Each opening opens the adb interface of the chosen phone.
export type SideloadPage = CompressionPage & PhoneOpener;
