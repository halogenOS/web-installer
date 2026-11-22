// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { PARTIAL_CONTENT, rangeHeader } from "../remote/byte_range.ts";
import { canDownload, canReadByRange, fetchRemoteRange, waitFor } from "../remote/fetch.ts";
import { RangedFile } from "../remote/ranged_file.ts";
import { RequestScheduler, monotonicMilliseconds } from "../remote/request_scheduler.ts";
import { FetchedReleaseSite } from "../remote/release_site.ts";
import type { BodySink, ReportRetry } from "../remote/transfer.ts";
import { InstallStore } from "../store/install_store.ts";
import type {
  DownloadTarget,
  FileDigest,
  KeptFile,
  PageFile,
  PageSink,
  PauseBeforeRetry,
  PickedPageFile,
  Progress,
  RangeArrival,
  RangeDownloadTarget,
  StoragePage,
  TransferResult,
} from "../wasm/contract.ts";
import { CpuPorts } from "./cpu_ports.ts";
import { WorkerMessageKind, type WorkerMessage } from "./messages.ts";
import { PickedFile } from "./picked_file.ts";

export interface StoragePorts {
  filesPicked: () => Promise<File[]>;
  pauseBeforeRetry: PauseBeforeRetry;
  post: (message: WorkerMessage) => void;
  cpuPorts: readonly MessagePort[];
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
  readonly #store = new InstallStore();
  readonly #scheduler = new RequestScheduler(monotonicMilliseconds);

  constructor(ports: StoragePorts) {
    this.post = ports.post;
    this.#ports = ports;
    this.#reportRetry = (failedAttempts) => {
      ports.post({ kind: WorkerMessageKind.Retrying, failedAttempts });
    };
    this.#site = new FetchedReleaseSite(ports.pauseBeforeRetry, this.#reportRetry, this.#scheduler);
    this.cpu = new CpuPorts(ports.cpuPorts, (progress) => {
      this.report(progress);
    });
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

  createSharedFile(name: string, size: number): Promise<void> {
    return this.#store.createShared(name, size);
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
    { name, offset, length }: RangeDownloadTarget,
    arrival: RangeArrival,
  ): Promise<TransferResult<number>> {
    const file = this.#store.file(name);
    let stored = 0;
    const sink: BodySink<number> = {
      begin: () => {
        stored = 0;
        arrival.restart();
      },
      chunk: (bytes) => {
        const taken = arrival.take(bytes);
        file.writeAt(offset + stored, bytes.subarray(0, taken));
        stored += taken;
        return taken === bytes.length;
      },
      end: () => {
        file.flush();
        return Promise.resolve(stored);
      },
    };
    try {
      return await fetchRemoteRange(
        address,
        { offset, length },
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

  runOnCpu(job: object): Promise<object> {
    return this.cpu.run(job);
  }

  canReadByRange(address: string): Promise<boolean> {
    return canReadByRange(address, this.#ports.pauseBeforeRetry, this.#reportRetry, this.#scheduler);
  }

  canDownload(address: string): Promise<boolean> {
    return canDownload(address, this.#ports.pauseBeforeRetry, this.#reportRetry, this.#scheduler);
  }

  remoteFile(address: string, size: number): PageFile {
    return new RangedFile(address, size);
  }

  waitBeforeRetry(failedAttempts: number, milliseconds: number): Promise<void> {
    this.#reportRetry(failedAttempts);
    return waitFor(milliseconds);
  }

  async pickedFiles(): Promise<PickedPageFile[]> {
    const files = await this.#ports.filesPicked();
    return files.map((file) => ({ name: file.name, file }));
  }

  removeFile(name: string): Promise<void> {
    return this.#store.remove(name);
  }

  removeAllFiles(): Promise<void> {
    return this.#store.removeAll();
  }

  report(progress: Progress): void {
    this.post({ kind: WorkerMessageKind.Progress, progress });
  }
}
