// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { openSharedFile, type SyncFile } from "../store/install_store.ts";
import { endWorkerOnceItsFilesAreClosed } from "../store/worker_file_handles.ts";
import type init from "../wasm/web_installer_wasm.js";
import type { compressChunk, runCpuJob } from "../wasm/web_installer_wasm.js";
import type { CpuPage, PageFile, PageSink, Progress } from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuTask, type CpuReply } from "./cpu_messages.ts";
import { PageMessageKind, readPageMessage, UnreadableMessageError } from "./messages.ts";
import { PickedFile } from "./picked_file.ts";

export interface CpuEngineExports {
  init: typeof init;
  compressChunk: typeof compressChunk;
  runCpuJob: typeof runCpuJob;
}

export interface CpuWorkerScope {
  onmessage: ((event: MessageEvent<unknown>) => void) | null;
  close(): void;
}

class WorkerCpuPage implements CpuPage {
  readonly #port: MessagePort;
  readonly #sharedFiles = new Map<string, Promise<SyncFile>>();

  constructor(port: MessagePort) {
    this.#port = port;
  }

  readFile(file: File): PageFile {
    return new PickedFile(file);
  }

  sharedFile(name: string): Promise<PageFile> {
    return this.#openShared(name);
  }

  async fileFrom(name: string, offset: number): Promise<PageSink> {
    return (await this.#openShared(name)).sinkFrom(offset);
  }

  report(progress: Progress): void {
    const reply: CpuReply = { kind: CpuReplyKind.Report, progress };
    this.#port.postMessage(reply);
  }

  async flushSharedFiles(): Promise<void> {
    for (const file of await this.#openedSharedFiles()) file.flush();
  }

  async closeSharedFiles(): Promise<void> {
    const opened = this.#openedSharedFiles();
    this.#sharedFiles.clear();
    for (const file of await opened) file.close();
  }

  #openShared(name: string): Promise<SyncFile> {
    const opening = this.#sharedFiles.get(name) ?? openSharedFile(name);
    this.#sharedFiles.set(name, opening);
    return opening;
  }

  async #openedSharedFiles(): Promise<SyncFile[]> {
    const openings = await Promise.allSettled(this.#sharedFiles.values());
    return openings.flatMap((opening) => (opening.status === "fulfilled" ? [opening.value] : []));
  }
}

interface Answer {
  reply: CpuReply;
  transfer: Transferable[];
}

async function endOfJob(page: WorkerCpuPage, run: Promise<object>): Promise<Answer> {
  const reply = await run;
  await page.flushSharedFiles();
  return { reply: { kind: CpuReplyKind.JobDone, reply }, transfer: [] };
}

export function runCpuWorker(scope: CpuWorkerScope, engine: CpuEngineExports): void {
  async function perform(message: unknown, port: MessagePort): Promise<Answer> {
    const task = readCpuTask(message);
    if (task === undefined) {
      throw new UnreadableMessageError("The engine worker sent a message that the processor worker cannot read.");
    }
    await engine.init();
    switch (task.kind) {
      case CpuTaskKind.Compress: {
        const bytes = engine.compressChunk(task.operation, task.bytes);
        return { reply: { kind: CpuReplyKind.Compressed, bytes }, transfer: [bytes.buffer] };
      }
      case CpuTaskKind.Job: {
        const page = new WorkerCpuPage(port);
        try {
          return await endOfJob(page, engine.runCpuJob(page, task.job));
        } finally {
          await page.closeSharedFiles();
        }
      }
    }
  }

  function workOnTasksFrom(port: MessagePort): void {
    port.onmessage = (event: MessageEvent<unknown>) => {
      perform(event.data, port).then(
        ({ reply, transfer }) => {
          port.postMessage(reply, transfer);
        },
        (cause: unknown) => {
          const failure = cause instanceof Error ? cause : new Error(String(cause));
          const reply: CpuReply = { kind: CpuReplyKind.Failed, name: failure.name, message: failure.message };
          port.postMessage(reply);
        },
      );
    };
  }

  scope.onmessage = (event: MessageEvent<unknown>) => {
    const message = event.data;
    if (message instanceof MessagePort) {
      workOnTasksFrom(message);
    } else if (readPageMessage(message)?.kind === PageMessageKind.Stop) {
      endWorkerOnceItsFilesAreClosed(scope);
    } else {
      throw new UnreadableMessageError("The page sent a message that the processor worker cannot read.");
    }
  };
}
