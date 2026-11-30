// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { isRecord } from "../engine/posted_record.ts";

export const StoredFileRequestKind = {
  Size: "size",
  Read: "read",
  Write: "write",
  Flush: "flush",
  RefusalText: "refusal_text",
} as const;
type StoredFileRequestKind = (typeof StoredFileRequestKind)[keyof typeof StoredFileRequestKind];

export type StoredFileRequest =
  | { kind: typeof StoredFileRequestKind.Size; name: string }
  | { kind: typeof StoredFileRequestKind.Read; name: string; offset: number; length: number }
  | { kind: typeof StoredFileRequestKind.Write; name: string; offset: number; length: number }
  | { kind: typeof StoredFileRequestKind.Flush; name: string }
  | { kind: typeof StoredFileRequestKind.RefusalText };

export interface StoredFilePort {
  postMessage(message: object): void;
  onmessage: ((event: MessageEvent<unknown>) => void) | null;
}

export interface StoredFileExchangeMessage {
  request: StoredFileRequest;
  exchange: SharedArrayBuffer;
}

export const StoredFileAnswerKind = { Given: "given", Refused: "refused" } as const;

export type StoredFileAnswer =
  | { kind: typeof StoredFileAnswerKind.Given }
  | { kind: typeof StoredFileAnswerKind.Refused; refusalLength: number };

const AnswerState = { Asked: 0, Given: 1, Refused: 2 } as const;
type AnswerState = (typeof AnswerState)[keyof typeof AnswerState];

const STATE_INDEX = 0;
const SIZE_AT = Float64Array.BYTES_PER_ELEMENT;
const REFUSAL_LENGTH_AT = SIZE_AT + Float64Array.BYTES_PER_ELEMENT;
const DATA_AT = REFUSAL_LENGTH_AT + Float64Array.BYTES_PER_ELEMENT;

export class StoredFileExchange {
  readonly buffer: SharedArrayBuffer;
  readonly data: Uint8Array;
  readonly #state: Int32Array;
  readonly #numbers: DataView;

  private constructor(buffer: SharedArrayBuffer) {
    this.buffer = buffer;
    this.data = new Uint8Array(buffer, DATA_AT);
    this.#state = new Int32Array(buffer, 0, 1);
    this.#numbers = new DataView(buffer, 0, DATA_AT);
  }

  static withRoom(room: number): StoredFileExchange {
    return new StoredFileExchange(new SharedArrayBuffer(DATA_AT + room));
  }

  static of(buffer: unknown): StoredFileExchange | undefined {
    return buffer instanceof SharedArrayBuffer && buffer.byteLength >= DATA_AT
      ? new StoredFileExchange(buffer)
      : undefined;
  }

  ask(post: (message: StoredFileExchangeMessage) => void, request: StoredFileRequest): StoredFileAnswer {
    Atomics.store(this.#state, STATE_INDEX, AnswerState.Asked);
    post({ request, exchange: this.buffer });
    Atomics.wait(this.#state, STATE_INDEX, AnswerState.Asked);
    return Atomics.load(this.#state, STATE_INDEX) === AnswerState.Given
      ? { kind: StoredFileAnswerKind.Given }
      : { kind: StoredFileAnswerKind.Refused, refusalLength: this.#numbers.getFloat64(REFUSAL_LENGTH_AT) };
  }

  givenSize(): number {
    return this.#numbers.getFloat64(SIZE_AT);
  }

  give(): void {
    this.#answer(AnswerState.Given);
  }

  giveSize(size: number): void {
    this.#numbers.setFloat64(SIZE_AT, size);
    this.#answer(AnswerState.Given);
  }

  refuse(refusalLength: number): void {
    this.#numbers.setFloat64(REFUSAL_LENGTH_AT, refusalLength);
    this.#answer(AnswerState.Refused);
  }

  #answer(state: AnswerState): void {
    Atomics.store(this.#state, STATE_INDEX, state);
    Atomics.notify(this.#state, STATE_INDEX);
  }
}

function isByteCount(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

type RequestFields = Record<string, unknown>;

const READ_REQUEST: Record<StoredFileRequestKind, (fields: RequestFields, room: number) => StoredFileRequest | undefined> =
  {
    [StoredFileRequestKind.Size]: ({ name }) =>
      typeof name === "string" ? { kind: StoredFileRequestKind.Size, name } : undefined,
    [StoredFileRequestKind.Read]: ({ name, offset, length }, room) =>
      typeof name === "string" && isByteCount(offset) && isByteCount(length) && length <= room
        ? { kind: StoredFileRequestKind.Read, name, offset, length }
        : undefined,
    [StoredFileRequestKind.Write]: ({ name, offset, length }, room) =>
      typeof name === "string" && isByteCount(offset) && isByteCount(length) && length <= room
        ? { kind: StoredFileRequestKind.Write, name, offset, length }
        : undefined,
    [StoredFileRequestKind.Flush]: ({ name }) =>
      typeof name === "string" ? { kind: StoredFileRequestKind.Flush, name } : undefined,
    [StoredFileRequestKind.RefusalText]: () => ({ kind: StoredFileRequestKind.RefusalText }),
  };

const REQUEST_KINDS: readonly unknown[] = Object.values(StoredFileRequestKind);

function isRequestKind(value: unknown): value is StoredFileRequestKind {
  return REQUEST_KINDS.includes(value);
}

export interface ArrivedStoredFileRequest {
  exchange: StoredFileExchange;
  request: StoredFileRequest | undefined;
}

export function readStoredFileRequest(data: unknown): ArrivedStoredFileRequest | undefined {
  if (!isRecord(data)) return undefined;
  const exchange = StoredFileExchange.of(data.exchange);
  if (exchange === undefined) return undefined;
  const { request } = data;
  if (!isRecord(request) || !isRequestKind(request.kind)) return { exchange, request: undefined };
  return { exchange, request: READ_REQUEST[request.kind](request, exchange.data.length) };
}
