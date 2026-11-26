// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { ChunkOperationKind, TransferEnd, TransferFailureKind } from "./contract_constants.ts";
import type {
  CpuJob,
  CpuJobOutcome,
  DownloadTarget,
  KeptFile,
  PhoneOpening,
  PickedPageFile,
  Progress,
  RangeDownloadTarget,
  Transfer,
  TransferFailure,
} from "./web_installer_wasm.js";

export type {
  AwaitedFile,
  BlockDownload,
  BuildStep,
  compressChunk,
  CpuFailure,
  CpuJob,
  CpuJobOutcome,
  DownloadTarget,
  InitOutput,
  install,
  InstallFailure,
  InstallPlan,
  KeptFile,
  ListedRelease,
  listReleases,
  pauseBeforeRetry,
  PhoneCheck,
  PhoneOpening,
  phoneProblemFailure,
  PhoneReading,
  PickedPageFile,
  Progress,
  RangeDownloadTarget,
  ReleaseFetch,
  ReleasesToChoose,
  runCpuJob,
  saveDialogFailure,
  savePackage,
  Step,
  TransferFailure,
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

export class RangeReadFailure extends Error {
  override readonly name = "RangeReadFailure";
  readonly failure: TransferFailure;

  constructor(failure: TransferFailure) {
    super(`The range request failed: ${failure.kind}.`);
    this.failure = failure;
  }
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
  restart(): void;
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
  // Writes each byte that the host sends at the place of the target that the digest has received up to, hands it to
  // the digest, and asks the host only for the bytes past that place. A digest that already covers the first bytes of
  // the target makes the download continue them.
  download(address: string, target: DownloadTarget, digest: FileDigest): Promise<TransferResult<number>>;
  downloadRange(address: string, target: RangeDownloadTarget, arrival: RangeArrival): Promise<TransferResult<number>>;
  file(name: string): PageFile;
  fileFrom(name: string, offset: number): PageSink;
  sealedFile(name: string): Promise<File>;
  readFile(file: File): PageFile;
  runOnCpu(job: CpuJob): Promise<CpuJobOutcome>;
  canReadByRange(address: string): Promise<boolean>;
  canDownload(address: string): Promise<boolean>;
  remoteFile(address: string, size: number): PageFile;
  waitBeforeRetry(failedAttempts: number, milliseconds: number): Promise<void>;
  pickedFiles(): Promise<PickedPageFile[]>;
  removeFile(name: string): Promise<void>;
  removeAllFiles(): Promise<void>;
  report(progress: Progress): void;
}

export interface CpuPage extends Pick<StoragePage, "readFile" | "report"> {
  sharedFile(name: string): Promise<PageFile>;
  fileFrom(name: string, offset: number): Promise<PageSink>;
}

export interface InstallPage extends StoragePage {
  openPhone(): Promise<PhoneOpening>;
  reopenPhone(): Promise<PhoneOpening>;
  showPhoneMessage(text: string): void;
}

export interface PackagePage extends StoragePage {
  writePackage(bytes: Uint8Array<ArrayBuffer>): Promise<void>;
  closePackage(): Promise<void>;
  storedPackageName(): string | undefined;
  chunkCompressors(): number;
  compressChunk(kind: ChunkOperationKind, chunk: Uint8Array<ArrayBuffer>): Promise<Uint8Array>;
}
