// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { UnreadableMessageError } from "../engine/messages.ts";
import { reportOf } from "../engine/reported_error.ts";
import type { InstallStore } from "./install_store.ts";
import {
  CallOutcomeKind,
  StoredFileCallKind,
  readStoredFileCall,
  type CallAnswerMessage,
  type CallOutcome,
  type StoredFileCall,
} from "./stored_file_calls.ts";
import {
  StoredFileRequestKind,
  readStoredFileRequest,
  type StoredFileExchange,
  type StoredFilePort,
  type StoredFileRequest,
} from "./stored_file_exchange.ts";
import { storedFileFailureOf } from "./stored_file_failure.ts";

function performStoredFileRequest(store: InstallStore, request: StoredFileRequest, exchange: StoredFileExchange): void {
  switch (request.kind) {
    case StoredFileRequestKind.Size:
      exchange.giveSize(store.file(request.name).size());
      return;
    case StoredFileRequestKind.Read:
      store.file(request.name).readInto(request.offset, exchange.data.subarray(0, request.length));
      exchange.give();
      return;
    case StoredFileRequestKind.Write:
      store.file(request.name).writeAt(request.offset, exchange.data.subarray(0, request.length));
      exchange.give();
      return;
    case StoredFileRequestKind.Flush:
      store.file(request.name).flush();
      exchange.give();
      return;
    case StoredFileRequestKind.RefusalText:
      throw new UnreadableMessageError("A refusal reason was asked for outside a refusal.");
  }
}

async function performStoredFileCall(store: InstallStore, call: StoredFileCall): Promise<CallOutcome> {
  switch (call.kind) {
    case StoredFileCallKind.Keep:
      return { kind: CallOutcomeKind.Kept, files: await store.keep(call.names) };
    case StoredFileCallKind.List:
      return { kind: CallOutcomeKind.Listed, files: await store.list() };
    case StoredFileCallKind.Create:
      await store.create(call.name, call.size);
      return { kind: CallOutcomeKind.Done };
    case StoredFileCallKind.CreateSessionFile:
      await store.createSessionFile(call.name, call.size);
      return { kind: CallOutcomeKind.Done };
    case StoredFileCallKind.Seal:
      return { kind: CallOutcomeKind.Sealed, file: await store.seal(call.name) };
    case StoredFileCallKind.Remove:
      await store.remove(call.name);
      return { kind: CallOutcomeKind.Done };
  }
}

async function answerStoredFileCall(port: StoredFilePort, store: InstallStore, id: number, call: StoredFileCall): Promise<void> {
  let outcome: CallOutcome;
  try {
    outcome = await performStoredFileCall(store, call);
  } catch (cause) {
    outcome = { kind: CallOutcomeKind.Failed, failure: storedFileFailureOf(cause) };
  }
  const answer: CallAnswerMessage = { id, outcome };
  port.postMessage(answer);
}

class StoredFileRequests {
  readonly #store: InstallStore;
  #unfetchedRefusal: Uint8Array | undefined;

  constructor(store: InstallStore) {
    this.#store = store;
  }

  answer(request: StoredFileRequest | undefined, exchange: StoredFileExchange): void {
    if (request?.kind === StoredFileRequestKind.RefusalText) {
      this.#giveRefusal(exchange);
      return;
    }
    try {
      if (request === undefined) {
        throw new UnreadableMessageError("A worker sent a stored file request that cannot be read.");
      }
      performStoredFileRequest(this.#store, request, exchange);
    } catch (cause) {
      this.#refuse(cause, exchange);
    }
  }

  #refuse(cause: unknown, exchange: StoredFileExchange): void {
    const text = new TextEncoder().encode(JSON.stringify(reportOf(cause)));
    if (text.length <= exchange.data.length) {
      exchange.data.set(text);
      this.#unfetchedRefusal = undefined;
    } else {
      this.#unfetchedRefusal = text;
    }
    exchange.refuse(text.length);
  }

  #giveRefusal(exchange: StoredFileExchange): void {
    const text = this.#unfetchedRefusal;
    this.#unfetchedRefusal = undefined;
    if (text === undefined || text.length > exchange.data.length) {
      exchange.refuse(0);
      return;
    }
    exchange.data.set(text);
    exchange.give();
  }
}

export function answerStoredFilesOn(port: StoredFilePort, store: InstallStore): void {
  const requests = new StoredFileRequests(store);
  port.onmessage = (event: MessageEvent<unknown>) => {
    const arrived = readStoredFileRequest(event.data);
    if (arrived !== undefined) {
      requests.answer(arrived.request, arrived.exchange);
      return;
    }
    const call = readStoredFileCall(event.data);
    if (call === undefined) {
      throw new UnreadableMessageError("A worker sent a message that the worker holding the stored files cannot read.");
    }
    void answerStoredFileCall(port, store, call.id, call.call);
  };
}
