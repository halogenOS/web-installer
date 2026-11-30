// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { UnreadableMessageError } from "../engine/messages.ts";
import { isRecord } from "../engine/posted_record.ts";
import { InstallStore } from "./install_store.ts";
import { answerStoredFilesOn } from "./stored_file_owner.ts";
import { endWorkerOnceItsFilesAreClosed, type WorkerFileHandles } from "./worker_file_handles.ts";

export const StoredFileWorkerMessageKind = {
  Serve: "serve",
  Stop: "stop",
} as const;

export type StoredFileWorkerMessage =
  | { kind: typeof StoredFileWorkerMessageKind.Serve; ports: MessagePort[] }
  | { kind: typeof StoredFileWorkerMessageKind.Stop };

export function readStoredFileWorkerMessage(data: unknown): StoredFileWorkerMessage | undefined {
  if (!isRecord(data)) return undefined;
  const { kind, ports } = data;
  if (kind === StoredFileWorkerMessageKind.Stop) return { kind };
  if (
    kind === StoredFileWorkerMessageKind.Serve &&
    Array.isArray(ports) &&
    ports.every((port) => port instanceof MessagePort)
  ) {
    return { kind, ports };
  }
  return undefined;
}

export interface StoredFileWorkerScope {
  onmessage: ((event: MessageEvent<unknown>) => void) | null;
  close(): void;
}

export function runStoredFileWorker(scope: StoredFileWorkerScope, handles: WorkerFileHandles): void {
  const store = new InstallStore(handles);
  scope.onmessage = (event: MessageEvent<unknown>) => {
    const message = readStoredFileWorkerMessage(event.data);
    if (message === undefined) {
      throw new UnreadableMessageError("The page sent a message that the worker holding the stored files cannot read.");
    }
    switch (message.kind) {
      case StoredFileWorkerMessageKind.Serve:
        for (const port of message.ports) answerStoredFilesOn(port, store);
        break;
      case StoredFileWorkerMessageKind.Stop:
        void store.removeSessionFiles().then(() => {
          endWorkerOnceItsFilesAreClosed(scope, handles);
        });
        break;
    }
  };
}
