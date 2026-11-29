// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { PARTIAL_CONTENT, rangeHeader } from "../remote/byte_range.ts";
import { canDownload, fetchRemoteRange, readByteByRange } from "../remote/fetch.ts";
import { RequestScheduler, monotonicMilliseconds } from "../remote/request_scheduler.ts";
import { FetchedReleaseSite } from "../remote/release_site.ts";
import type { BodySink, RangeSink, ReportRetry } from "../remote/transfer.ts";
import type { StoredFileClient } from "../store/stored_file_client.ts";
import type {
  CpuJob,
  CpuJobOutcome,
  DownloadTarget,
  FileDigest,
  JobWorkers,
  KeptFile,
  PageFile,
  PageSink,
  PauseBeforeRetry,
  PickedPageFile,
  Progress,
  RangeArrival,
  RangeDownloadTarget,
  StoragePage,
  StoredRange,
  TransferResult,
} from "../wasm/contract.ts";
import { CpuPorts, type ReaderRecord } from "./cpu_ports.ts";
import { WorkerMessageKind, type WorkerMessage } from "./messages.ts";
import { PickedFile } from "./picked_file.ts";

export interface StoragePorts {
  filesPicked: () => Promise<File[]>;
  pauseBeforeRetry: PauseBeforeRetry;
  post: (message: WorkerMessage) => void;
  cpuPorts: readonly MessagePort[];
  readerRecord: ReaderRecord;
  storedFiles: StoredFileClient;
}

// A host that answers the range with 206 continues the stored bytes, and the digest goes on over them. A host that
// answers with 200 sends the whole file again. A body that broke after all its bytes leaves no range to ask for.
function headersForMissingBytes(stored: number, size: number): Record<string, string> {
  return stored > 0 && stored < size ? { Range: rangeHeader({ offset: stored, length: size - stored }) } : {};
}

export class WorkerStoragePage implements StoragePage {
  protected readonly post: (message: WorkerMessage) => void;
  protected readonly cpu: CpuPorts;
  readonly #ports: StoragePorts;
  readonly #site: FetchedReleaseSite;
  readonly #reportRetry: ReportRetry;
  readonly #store: StoredFileClient;
  readonly #scheduler = new RequestScheduler(monotonicMilliseconds);

  constructor(ports: StoragePorts) {
    this.post = ports.post;
    this.#ports = ports;
    this.#store = ports.storedFiles;
    this.#reportRetry = (failedAttempts) => {
      ports.post({ kind: WorkerMessageKind.Retrying, failedAttempts });
    };
    this.#site = new FetchedReleaseSite(ports.pauseBeforeRetry, this.#reportRetry, this.#scheduler);
    this.cpu = new CpuPorts(ports.cpuPorts, ports.readerRecord, monotonicMilliseconds);
  }

  fetchReleases(): Promise<TransferResult<string>> {
    return this.#site.fetchReleases();
  }

  fetchReleaseManifest(release: bigint): Promise<TransferResult<string>> {
    return this.#site.fetchReleaseManifest(release);
  }

  keepFiles(names: string[]): Promise<KeptFile[]> {
    return this.#store.keep(names);
  }

  createFile(name: string, size: number): Promise<void> {
    return this.#store.create(name, size);
  }

  createSessionFile(name: string, size: number): Promise<void> {
    return this.#store.createSessionFile(name, size);
  }

  async download(
    address: string,
    { name, offset, size }: DownloadTarget,
    digest: FileDigest,
  ): Promise<TransferResult<number>> {
    const file = this.#store.file(name);
    const sink: BodySink<number> = {
      begin: (response) => {
        if (response.status !== PARTIAL_CONTENT) digest.restart();
      },
      chunk: (bytes) => {
        const received = digest.received();
        file.writeAt(offset + received, bytes.subarray(0, Math.max(0, size - received)));
        digest.update(bytes);
        return true;
      },
      end: () => Promise.resolve(digest.received()),
    };
    try {
      return await this.#site.fetch(address, sink, () => headersForMissingBytes(digest.received(), size));
    } finally {
      digest.free();
    }
  }

  async downloadRange(
    address: string,
    { name, offset, length, storedAt }: RangeDownloadTarget,
    arrival: RangeArrival,
  ): Promise<TransferResult<StoredRange>> {
    const file = this.#store.file(name);
    let stored = 0;
    const sink: RangeSink<StoredRange> = {
      chunk: (bytes) => {
        const taken = arrival.take(bytes);
        file.writeAt(storedAt + stored, bytes.subarray(0, taken));
        stored += taken;
        return taken === bytes.length && stored < length;
      },
      holdsWholeRange: () => stored === length,
      end: (lastAttempt) => {
        file.flush();
        return Promise.resolve({ stored, lastAttempt });
      },
    };
    try {
      return await fetchRemoteRange(
        address,
        () => ({ offset: offset + stored, length: length - stored }),
        sink,
        this.#reportRetry,
        this.#ports.pauseBeforeRetry,
        this.#scheduler,
      );
    } finally {
      arrival.free();
    }
  }

  file(name: string): PageFile {
    return this.#store.file(name);
  }

  fileFrom(name: string, offset: number): PageSink {
    return this.#store.file(name).sinkFrom(offset);
  }

  sealedFile(name: string): Promise<File> {
    return this.#store.seal(name);
  }

  readFile(file: File): PageFile {
    return new PickedFile(file);
  }

  runOnCpu(
    job: CpuJob,
    workers: JobWorkers,
    signal: AbortSignal,
    report: (progress: Progress) => void,
  ): Promise<CpuJobOutcome> {
    return this.cpu.run(job, workers, signal, report);
  }

  stockReaders(): number {
    return this.cpu.readersAtOnce();
  }

  readByteByRange(address: string, offset: number): Promise<number | undefined> {
    return readByteByRange(address, offset, this.#ports.pauseBeforeRetry, this.#reportRetry, this.#scheduler);
  }

  canDownload(address: string): Promise<boolean> {
    return canDownload(address, this.#ports.pauseBeforeRetry, this.#reportRetry, this.#scheduler);
  }

  async pickedFiles(): Promise<PickedPageFile[]> {
    const files = await this.#ports.filesPicked();
    return files.map((file) => ({ name: file.name, file }));
  }

  removeFile(name: string): Promise<void> {
    return this.#store.remove(name);
  }

  report(progress: Progress): void {
    this.post({ kind: WorkerMessageKind.Progress, progress });
  }
}
