// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { StoredFileClient } from "../store/stored_file_client.ts";
import type {
  compressChunk,
  CpuPage,
  growMemoryTo,
  heldMemory,
  PageFile,
  PageSink,
  Progress,
  runCpuJob,
} from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuTask, type CpuReply } from "./cpu_messages.ts";
import { loadOnce, type InitEngine, type LoadEngine } from "./load_once.ts";
import { UnreadableMessageError } from "./messages.ts";
import { PickedFile } from "./picked_file.ts";
import { isRecord } from "./posted_record.ts";
import { reportOf } from "./reported_error.ts";

export interface CpuEngineExports {
  init: InitEngine;
  compressChunk: typeof compressChunk;
  runCpuJob: typeof runCpuJob;
  heldMemory: typeof heldMemory;
  growMemoryTo: typeof growMemoryTo;
}

export interface CpuWorkerScope {
  onmessage: ((event: MessageEvent<unknown>) => void) | null;
  close(): void;
}

export interface CpuWorkerStart {
  tasks: MessagePort;
  storedFiles: MessagePort;
  engine: WebAssembly.Module;
}

export function readCpuWorkerStart(data: unknown): CpuWorkerStart | undefined {
  if (!isRecord(data)) return undefined;
  const { tasks, storedFiles, engine } = data;
  return tasks instanceof MessagePort && storedFiles instanceof MessagePort && engine instanceof WebAssembly.Module
    ? { tasks, storedFiles, engine }
    : undefined;
}

class CountedReads implements PageFile {
  readonly #file: PageFile;
  readonly #counted: (bytes: number) => void;

  constructor(file: PageFile, counted: (bytes: number) => void) {
    this.#file = file;
    this.#counted = counted;
  }

  size(): number {
    return this.#file.size();
  }

  read(offset: number, length: number): Uint8Array {
    const bytes = this.#file.read(offset, length);
    this.#counted(bytes.length);
    return bytes;
  }
}

class WorkerCpuPage implements CpuPage {
  readonly #port: MessagePort;
  readonly #storedFiles: StoredFileClient;
  #readBytes = 0;

  constructor(port: MessagePort, storedFiles: StoredFileClient) {
    this.#port = port;
    this.#storedFiles = storedFiles;
  }

  readBytes(): number {
    return this.#readBytes;
  }

  readFile(file: File): PageFile {
    return this.#counted(new PickedFile(file));
  }

  file(name: string): PageFile {
    return this.#counted(this.#storedFiles.file(name));
  }

  #counted(file: PageFile): PageFile {
    return new CountedReads(file, (bytes) => {
      this.#readBytes += bytes;
    });
  }

  fileFrom(name: string, offset: number): PageSink {
    return this.#storedFiles.file(name).sinkFrom(offset);
  }

  report(progress: Progress): void {
    const reply: CpuReply = { kind: CpuReplyKind.Report, progress };
    this.#port.postMessage(reply);
  }
}

interface Answer {
  reply: CpuReply;
  transfer: Transferable[];
}

export function runCpuWorker(scope: CpuWorkerScope, engine: CpuEngineExports): void {
  async function perform(
    message: unknown,
    port: MessagePort,
    storedFiles: StoredFileClient,
    loadEngine: LoadEngine,
  ): Promise<Answer> {
    const task = readCpuTask(message);
    if (task === undefined) {
      throw new UnreadableMessageError("The engine worker sent a message that the processor worker cannot read.");
    }
    await loadEngine();
    if (!engine.growMemoryTo(task.memoryToHold)) return { reply: { kind: CpuReplyKind.MemoryRefused }, transfer: [] };
    switch (task.kind) {
      case CpuTaskKind.Compress: {
        const bytes = engine.compressChunk(task.operation, task.bytes);
        return { reply: { kind: CpuReplyKind.Compressed, bytes }, transfer: [bytes.buffer] };
      }
      case CpuTaskKind.Job: {
        const page = new WorkerCpuPage(port, storedFiles);
        const reply = await engine.runCpuJob(page, task.job);
        return {
          reply: { kind: CpuReplyKind.JobDone, reply, readBytes: page.readBytes(), heldMemory: engine.heldMemory() },
          transfer: [],
        };
      }
    }
  }

  function workOnTasksFrom(port: MessagePort, storedFiles: StoredFileClient, loadEngine: LoadEngine): void {
    port.onmessage = (event: MessageEvent<unknown>) => {
      perform(event.data, port, storedFiles, loadEngine).then(
        ({ reply, transfer }) => {
          port.postMessage(reply, transfer);
          if (reply.kind === CpuReplyKind.MemoryRefused) scope.close();
        },
        (cause: unknown) => {
          const reply: CpuReply = { kind: CpuReplyKind.Failed, ...reportOf(cause) };
          port.postMessage(reply);
        },
      );
    };
  }

  scope.onmessage = (event: MessageEvent<unknown>) => {
    const start = readCpuWorkerStart(event.data);
    if (start === undefined) {
      throw new UnreadableMessageError("The page sent a message that the processor worker cannot read.");
    }
    workOnTasksFrom(
      start.tasks,
      new StoredFileClient(start.storedFiles),
      loadOnce(() => engine.init(start.engine)),
    );
  };
}
