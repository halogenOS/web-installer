// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PhoneId } from "../device/usb.ts";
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
    this.#worker.postMessage(start, cpu.ports);
  }

  choosePhoneAgain(phone: PhoneId): void {
    this.#post({ kind: PageMessageKind.PhoneChosen, phone });
  }

  pickFiles(files: File[]): void {
    this.#post({ kind: PageMessageKind.FilesPicked, files });
  }

  end(): void {
    for (const worker of [this.#worker, ...this.#cpuWorkers]) worker.terminate();
  }

  #post(message: PageMessage): void {
    this.#worker.postMessage(message);
  }
}
