// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { StoredFileClient } from "../store/stored_file_client.ts";
import type { compressChunk, CpuPage, PageFile, PageSink, Progress, runCpuJob } from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuTask, type CpuReply } from "./cpu_messages.ts";
import { loadOnce, type InitEngine, type LoadEngine } from "./load_once.ts";
import { UnreadableMessageError, isRecord } from "./messages.ts";
import { PickedFile } from "./picked_file.ts";
import { reportOf } from "./reported_error.ts";

export interface CpuEngineExports {
  init: InitEngine;
  compressChunk: typeof compressChunk;
  runCpuJob: typeof runCpuJob;
}

export interface CpuWorkerScope {
  onmessage: ((event: MessageEvent<unknown>) => void) | null;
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

class WorkerCpuPage implements CpuPage {
  readonly #port: MessagePort;
  readonly #storedFiles: StoredFileClient;

  constructor(port: MessagePort, storedFiles: StoredFileClient) {
    this.#port = port;
    this.#storedFiles = storedFiles;
  }

  readFile(file: File): PageFile {
    return new PickedFile(file);
  }

  file(name: string): PageFile {
    return this.#storedFiles.file(name);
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
    switch (task.kind) {
      case CpuTaskKind.Compress: {
        const bytes = engine.compressChunk(task.operation, task.bytes);
        return { reply: { kind: CpuReplyKind.Compressed, bytes }, transfer: [bytes.buffer] };
      }
      case CpuTaskKind.Job: {
        const reply = await engine.runCpuJob(new WorkerCpuPage(port, storedFiles), task.job);
        return { reply: { kind: CpuReplyKind.JobDone, reply }, transfer: [] };
      }
    }
  }

  function workOnTasksFrom(port: MessagePort, storedFiles: StoredFileClient, loadEngine: LoadEngine): void {
    port.onmessage = (event: MessageEvent<unknown>) => {
      perform(event.data, port, storedFiles, loadEngine).then(
        ({ reply, transfer }) => {
          port.postMessage(reply, transfer);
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
