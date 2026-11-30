// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { UnreadableMessageError } from "../engine/messages.ts";
import { errorOf, readReportedError } from "../engine/reported_error.ts";
import type { KeptFile, PageFile, PageSink } from "../wasm/contract.ts";
import { SinkFrom, type WritesAtOffsets } from "./sink_from.ts";
import {
  CallOutcomeKind,
  StoredFileCallKind,
  readCallAnswer,
  type CallOutcome,
  type StoredFileCall,
  type StoredFileCallMessage,
} from "./stored_file_calls.ts";
import {
  StoredFileAnswerKind,
  StoredFileExchange,
  StoredFileRequestKind,
  type StoredFileExchangeMessage,
  type StoredFilePort,
  type StoredFileRequest,
} from "./stored_file_exchange.ts";
import { errorOfStoredFileFailure } from "./stored_file_failure.ts";

type OutcomeOf<K extends CallOutcome["kind"]> = Extract<CallOutcome, { kind: K }>;

function isOutcomeOf<K extends CallOutcome["kind"]>(outcome: CallOutcome, kind: K): outcome is OutcomeOf<K> {
  return outcome.kind === kind;
}

function errorOfRefusal(text: Uint8Array): Error {
  const reported = readReportedError(JSON.parse(new TextDecoder().decode(text)));
  return reported === undefined
    ? new UnreadableMessageError("The worker that holds the stored files refused with a reason that cannot be read.")
    : errorOf(reported);
}

// A thread waits for each stored file request with its thread blocked, and a worker holding the stored files that has
// ended answers none, so a client that let go of that worker fails every later ask at once.
export class StoredFileClientClosedError extends Error {
  override name = "StoredFileClientClosedError";
}

interface WaitingCall {
  answer: (outcome: CallOutcome) => void;
  fail: (cause: Error) => void;
}

export class StoredFileClient {
  readonly #port: StoredFilePort;
  readonly #waitingCalls = new Map<number, WaitingCall>();
  #failure: Error | undefined;
  #exchange = StoredFileExchange.withRoom(0);
  #nextCall = 0;

  constructor(port: StoredFilePort) {
    this.#port = port;
    port.onmessage = (event: MessageEvent<unknown>) => {
      const answer = readCallAnswer(event.data);
      if (answer === undefined) {
        const unreadable = new UnreadableMessageError(
          "The worker that holds the stored files sent an answer that cannot be read.",
        );
        this.fail(unreadable);
        throw unreadable;
      }
      this.#waitingCalls.get(answer.id)?.answer(answer.outcome);
      this.#waitingCalls.delete(answer.id);
    };
  }

  fail(cause: Error): void {
    this.#failure = cause;
    for (const waiting of this.#waitingCalls.values()) waiting.fail(cause);
    this.#waitingCalls.clear();
  }

  close(): void {
    this.fail(new StoredFileClientClosedError("This worker asks for no stored file any more."));
  }

  file(name: string): StoredFileAccess {
    return new StoredFileAccess(this, name);
  }

  size(name: string): number {
    this.#ask(this.#exchange, { kind: StoredFileRequestKind.Size, name });
    return this.#exchange.givenSize();
  }

  read(name: string, offset: number, length: number): Uint8Array {
    const exchange = this.#exchangeWithRoom(length);
    this.#ask(exchange, { kind: StoredFileRequestKind.Read, name, offset, length });
    return exchange.data.subarray(0, length);
  }

  write(name: string, offset: number, bytes: Uint8Array): void {
    const exchange = this.#exchangeWithRoom(bytes.length);
    exchange.data.set(bytes);
    this.#ask(exchange, { kind: StoredFileRequestKind.Write, name, offset, length: bytes.length });
  }

  flush(name: string): void {
    this.#ask(this.#exchange, { kind: StoredFileRequestKind.Flush, name });
  }

  async keep(names: string[]): Promise<KeptFile[]> {
    return (await this.#call({ kind: StoredFileCallKind.Keep, names }, CallOutcomeKind.Kept)).files;
  }

  async list(): Promise<KeptFile[]> {
    return (await this.#call({ kind: StoredFileCallKind.List }, CallOutcomeKind.Listed)).files;
  }

  async create(name: string, size: number): Promise<void> {
    await this.#call({ kind: StoredFileCallKind.Create, name, size }, CallOutcomeKind.Done);
  }

  async createSessionFile(name: string, size: number): Promise<void> {
    await this.#call({ kind: StoredFileCallKind.CreateSessionFile, name, size }, CallOutcomeKind.Done);
  }

  async seal(name: string): Promise<File> {
    return (await this.#call({ kind: StoredFileCallKind.Seal, name }, CallOutcomeKind.Sealed)).file;
  }

  async remove(name: string): Promise<void> {
    await this.#call({ kind: StoredFileCallKind.Remove, name }, CallOutcomeKind.Done);
  }

  #exchangeWithRoom(room: number): StoredFileExchange {
    if (this.#exchange.data.length < room) this.#exchange = StoredFileExchange.withRoom(room);
    return this.#exchange;
  }

  #post = (message: StoredFileExchangeMessage): void => {
    this.#port.postMessage(message);
  };

  #ask(exchange: StoredFileExchange, request: StoredFileRequest): void {
    if (this.#failure !== undefined) throw this.#failure;
    const answer = exchange.ask(this.#post, request);
    if (answer.kind === StoredFileAnswerKind.Refused) throw this.#refusal(answer.refusalLength);
  }

  #refusal(length: number): Error {
    if (length > this.#exchange.data.length) {
      const exchange = this.#exchangeWithRoom(length);
      const answer = exchange.ask(this.#post, { kind: StoredFileRequestKind.RefusalText });
      if (answer.kind === StoredFileAnswerKind.Refused) {
        return new UnreadableMessageError("The worker that holds the stored files refused without a reason.");
      }
    }
    return errorOfRefusal(this.#exchange.data.slice(0, length));
  }

  #call<K extends CallOutcome["kind"]>(call: StoredFileCall, expected: K): Promise<OutcomeOf<K>> {
    if (this.#failure !== undefined) return Promise.reject(this.#failure);
    const id = this.#nextCall;
    this.#nextCall += 1;
    return new Promise((resolve, reject) => {
      const answer = (outcome: CallOutcome): void => {
        if (isOutcomeOf(outcome, CallOutcomeKind.Failed)) reject(errorOfStoredFileFailure(outcome.failure));
        else if (isOutcomeOf(outcome, expected)) resolve(outcome);
        else reject(new UnreadableMessageError(`The worker that holds the stored files answered ${call.kind} with ${outcome.kind}.`));
      };
      this.#waitingCalls.set(id, { answer, fail: reject });
      const message: StoredFileCallMessage = { id, call };
      this.#port.postMessage(message);
    });
  }
}

class StoredFileAccess implements PageFile, WritesAtOffsets {
  readonly #files: StoredFileClient;
  readonly #name: string;

  constructor(files: StoredFileClient, name: string) {
    this.#files = files;
    this.#name = name;
  }

  size(): number {
    return this.#files.size(this.#name);
  }

  read(offset: number, length: number): Uint8Array {
    return this.#files.read(this.#name, offset, length);
  }

  writeAt(offset: number, bytes: Uint8Array): void {
    this.#files.write(this.#name, offset, bytes);
  }

  flush(): void {
    this.#files.flush(this.#name);
  }

  sinkFrom(offset: number): PageSink {
    return new SinkFrom(this, offset);
  }
}
