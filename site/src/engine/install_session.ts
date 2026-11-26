// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PhoneId } from "../device/usb.ts";
import { runSessionAlone } from "../store/stored_file_locks.ts";
import {
  PageMessageKind,
  readWorkerMessage,
  type PageMessage,
  type WorkerMessage,
} from "./messages.ts";

export interface InstallEvents {
  onMessage: (message: WorkerMessage) => void;
  onCrash: (report: string) => void;
}

interface CpuWorkers {
  workers: Worker[];
  ports: MessagePort[];
}

function startCpuWorkers(events: InstallEvents): CpuWorkers {
  const channels = Array.from({ length: navigator.hardwareConcurrency }, () => new MessageChannel());
  const workers = channels.map(({ port1 }) => {
    const worker = new Worker(new URL("./cpu_worker_main.ts", import.meta.url), { type: "module" });
    worker.onerror = (event) => {
      events.onCrash(event.message);
    };
    worker.postMessage(port1, [port1]);
    return worker;
  });
  return { workers, ports: channels.map(({ port2 }) => port2) };
}

export class InstallSession {
  readonly #worker: Worker;
  readonly #cpuWorkers: Worker[];
  readonly #ended = new AbortController();

  static install(phone: PhoneId, releaseTag: string, events: InstallEvents): InstallSession {
    const cpu = startCpuWorkers(events);
    return new InstallSession(events, { kind: PageMessageKind.Install, phone, releaseTag, cpuPorts: cpu.ports }, cpu);
  }

  static savePackage(file: FileSystemFileHandle, releaseTag: string, events: InstallEvents): InstallSession {
    const cpu = startCpuWorkers(events);
    return new InstallSession(
      events,
      { kind: PageMessageKind.SavePackage, file, releaseTag, cpuPorts: cpu.ports },
      cpu,
    );
  }

  private constructor(events: InstallEvents, start: PageMessage, cpu: CpuWorkers) {
    this.#worker = new Worker(new URL("./engine_worker_main.ts", import.meta.url), { type: "module" });
    this.#cpuWorkers = cpu.workers;
    this.#worker.onmessage = (event: MessageEvent<unknown>) => {
      const message = readWorkerMessage(event.data);
      if (message === undefined) events.onCrash("The engine worker sent a message that the page cannot read.");
      else events.onMessage(message);
    };
    this.#worker.onerror = (event) => {
      events.onCrash(event.message);
    };
    runSessionAlone(this.#ended.signal, () => {
      this.#worker.postMessage(start, cpu.ports);
    }).catch((cause: unknown) => {
      events.onCrash(String(cause));
    });
  }

  choosePhoneAgain(phone: PhoneId): void {
    this.#post({ kind: PageMessageKind.PhoneChosen, phone });
  }

  pickFiles(files: File[]): void {
    this.#post({ kind: PageMessageKind.FilesPicked, files });
  }

  // Each worker closes its stored files and ends by itself, see worker_file_handles.ts.
  end(): void {
    const stop: PageMessage = { kind: PageMessageKind.Stop };
    for (const worker of [this.#worker, ...this.#cpuWorkers]) {
      worker.onmessage = null;
      worker.onerror = null;
      worker.postMessage(stop);
    }
    this.#ended.abort();
  }

  #post(message: PageMessage): void {
    this.#worker.postMessage(message);
  }
}
