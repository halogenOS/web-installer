// SPDX-License-Identifier: GPL-3.0-only
import { PARTIAL_CONTENT, lastByteOf, rangeHeader, readContentRange, type ByteRange } from "./byte_range.ts";
import { AttemptLoad, type AttemptScheduler } from "./request_scheduler.ts";
import type {
  AttemptArrival,
  FinalFailure,
  PauseBeforeRetry,
  TransferFailure,
  TransferResult,
} from "../wasm/contract.ts";
import { TransferEnd, TransferFailureKind } from "../wasm/contract_constants.ts";

export interface RemotePorts {
  request: (href: string, init: RequestInit) => Promise<Response>;
  pauseBeforeRetry: PauseBeforeRetry;
  wait: (milliseconds: number) => Promise<void>;
  scheduler: AttemptScheduler;
  now: () => number;
}

export type ReportRetry = (failedAttempts: number) => void;

export interface BodySink<T> {
  begin(response: Response): void;
  chunk(bytes: Uint8Array<ArrayBuffer>): boolean;
  end(): Promise<T>;
}

export interface RangeSink<T> {
  chunk(bytes: Uint8Array<ArrayBuffer>): boolean;
  // Read when a body ends: a body that ends before the sink holds the whole range is a lost connection.
  holdsWholeRange(): boolean;
  end(lastAttempt: AttemptArrival): Promise<T>;
}

export interface RangeTransfer<T> {
  href: string;
  // Read before every attempt, so that a retry asks only for the bytes the sink still lacks.
  range: () => ByteRange;
  sink: RangeSink<T>;
  reportRetry: ReportRetry;
}

export interface RemoteTransfer<T> {
  href: string;
  // Read before every attempt, so that a retry can ask for only the bytes the sink still lacks.
  headers: () => Record<string, string>;
  sink: BodySink<T>;
  reportRetry: ReportRetry;
}

const LOST_CONNECTION: TransferFailure = { kind: TransferFailureKind.Connection };

const CROSS_ORIGIN_REFUSED: TransferFailure = { kind: TransferFailureKind.CrossOriginRefused };

export const ANONYMOUS = { credentials: "omit", referrerPolicy: "no-referrer" } as const;

interface Received<T> {
  kind: typeof TransferEnd.Received;
  value: T;
}

async function catchNetworkFailure<T, F>(work: Promise<T>, failed: F): Promise<T | F> {
  try {
    return await work;
  } catch (cause) {
    if (cause instanceof TypeError) return failed;
    throw cause;
  }
}

type SendRequest = (init: RequestInit) => Promise<Response>;

const NO_CORS_HEAD: RequestInit = { method: "HEAD", mode: "no-cors" };

const FILE_REQUEST: RequestInit = { method: "GET", mode: "cors" };

async function requestAgainAfterProbe(send: SendRequest): Promise<Response | TransferFailure> {
  const probe = await catchNetworkFailure(send(NO_CORS_HEAD), LOST_CONNECTION);
  if (!(probe instanceof Response)) return probe;
  return catchNetworkFailure(send(FILE_REQUEST), CROSS_ORIGIN_REFUSED);
}

async function requestFile(send: SendRequest): Promise<Response | TransferFailure> {
  const response = await catchNetworkFailure(send(FILE_REQUEST), LOST_CONNECTION);
  if (response instanceof Response) return response;
  return requestAgainAfterProbe(send);
}

async function cancelBody(response: Response): Promise<void> {
  if (response.body !== null) await catchNetworkFailure(response.body.cancel(), undefined);
}

async function failureOfStatus(response: Response): Promise<TransferFailure> {
  await cancelBody(response);
  return {
    kind: TransferFailureKind.Status,
    status: response.status,
    retryAfter: response.headers.get("retry-after") ?? undefined,
  };
}

async function receiveBody<T>(
  response: Response,
  sink: BodySink<T>,
  bodyIsWhole: () => boolean,
): Promise<Received<T> | TransferFailure> {
  const reader = (response.body ?? new Blob().stream()).getReader();
  let bodyEnded = false;
  try {
    sink.begin(response);
    for (;;) {
      const next = await catchNetworkFailure(reader.read(), LOST_CONNECTION);
      bodyEnded = "kind" in next || next.done;
      if ("kind" in next) return next;
      if (next.done && !bodyIsWhole()) return LOST_CONNECTION;
      if (next.done || !sink.chunk(next.value)) {
        return { kind: TransferEnd.Received, value: await sink.end() };
      }
    }
  } finally {
    if (!bodyEnded) await catchNetworkFailure(reader.cancel(), undefined);
  }
}

function convertToFinalFailure(failure: TransferFailure): FinalFailure {
  if (failure.kind === TransferFailureKind.Connection) {
    throw new Error("The engine returned no pause for a connection that failed.");
  }
  return failure;
}

type ReadResponse<T> = (response: Response) => Promise<Received<T> | TransferFailure>;

async function attemptTransfer<T>(
  send: SendRequest,
  readResponse: ReadResponse<T>,
  endRequest: () => void,
): Promise<Received<T> | TransferFailure> {
  const response = await requestFile(send);
  endRequest();
  return response instanceof Response ? readResponse(response) : response;
}

type TriedAttempt<T> =
  | Received<T>
  | { kind: typeof TransferEnd.Failed; failure: TransferFailure; pause: number | undefined };

function loadOf<T>(tried: TriedAttempt<T>): AttemptLoad {
  if (tried.kind === TransferEnd.Received) return AttemptLoad.Delivered;
  switch (tried.failure.kind) {
    case TransferFailureKind.Status:
      return tried.pause === undefined ? AttemptLoad.Delivered : AttemptLoad.HostBusy;
    case TransferFailureKind.Connection:
      return AttemptLoad.RequestFailed;
    case TransferFailureKind.CrossOriginRefused:
      return AttemptLoad.ReachedHost;
    case TransferFailureKind.WrongRange:
      return AttemptLoad.Delivered;
  }
}

async function tryAttempt<T>(
  send: SendRequest,
  readResponse: ReadResponse<T>,
  ports: RemotePorts,
  failedAttempts: number,
  endRequest: () => void,
): Promise<{ value: TriedAttempt<T>; load: AttemptLoad }> {
  const attempt = await attemptTransfer(send, readResponse, endRequest);
  const tried: TriedAttempt<T> =
    attempt.kind === TransferEnd.Received
      ? attempt
      : {
          kind: TransferEnd.Failed,
          failure: attempt,
          pause: ports.pauseBeforeRetry(attempt, failedAttempts + 1),
        };
  return { value: tried, load: loadOf(tried) };
}

async function sendWithRetries<T>(
  href: string,
  send: SendRequest,
  readResponse: ReadResponse<T>,
  reportRetry: ReportRetry,
  ports: RemotePorts,
): Promise<TransferResult<T>> {
  const origin = new URL(href).origin;
  let failedAttempts = 0;
  for (;;) {
    const tried = await ports.scheduler.run(origin, (endRequest) =>
      tryAttempt(send, readResponse, ports, failedAttempts, endRequest),
    );
    if (tried.kind === TransferEnd.Received) return tried;
    if (tried.pause === undefined) {
      return { kind: TransferEnd.Failed, failure: convertToFinalFailure(tried.failure) };
    }
    failedAttempts += 1;
    reportRetry(failedAttempts);
    await ports.wait(tried.pause);
  }
}

export function fetchWithRetries<T>(
  transfer: RemoteTransfer<T>,
  ports: RemotePorts,
): Promise<TransferResult<T>> {
  return sendWithRetries(
    transfer.href,
    (init) => ports.request(transfer.href, { ...init, ...ANONYMOUS, headers: transfer.headers() }),
    async (response) =>
      response.ok ? receiveBody(response, transfer.sink, () => true) : failureOfStatus(response),
    transfer.reportRetry,
    ports,
  );
}

// A host read across origins hides Content-Range unless it exposes the header, so a reply without it tells nothing.
function wrongRangeOf(response: Response, asked: ByteRange): TransferFailure | undefined {
  const contentRange = response.headers.get("content-range");
  if (contentRange === null) return undefined;
  const answered = readContentRange(contentRange);
  if (answered?.offset === asked.offset && lastByteOf(answered) <= lastByteOf(asked)) return undefined;
  return {
    kind: TransferFailureKind.WrongRange,
    firstByte: asked.offset,
    lastByte: lastByteOf(asked),
    contentRange,
  };
}

async function receiveRange<T>(
  response: Response,
  asked: ByteRange,
  sink: BodySink<T>,
  bodyIsWhole: () => boolean,
): Promise<Received<T> | TransferFailure> {
  if (response.status !== PARTIAL_CONTENT) return failureOfStatus(response);
  const wrongRange = wrongRangeOf(response, asked);
  if (wrongRange === undefined) return receiveBody(response, sink, bodyIsWhole);
  await cancelBody(response);
  return wrongRange;
}

// The sink ends with the bytes of the attempt that completed the range and the time from their first byte, so that
// the wait for a request and the attempts before take no part in the speed measured from them.
export function fetchRangeWithRetries<T>(
  transfer: RangeTransfer<T>,
  ports: RemotePorts,
): Promise<TransferResult<T>> {
  let asked = transfer.range();
  let firstByteAt: number | undefined;
  let received = 0;
  const sink: BodySink<T> = {
    begin: () => {
      firstByteAt = undefined;
      received = 0;
    },
    chunk: (bytes) => {
      firstByteAt ??= ports.now();
      received += bytes.length;
      return transfer.sink.chunk(bytes);
    },
    end: () => {
      const endedAt = ports.now();
      return transfer.sink.end({ bytes: received, milliseconds: endedAt - (firstByteAt ?? endedAt) });
    },
  };
  return sendWithRetries(
    transfer.href,
    (init) => {
      asked = transfer.range();
      return ports.request(transfer.href, { ...init, ...ANONYMOUS, headers: { Range: rangeHeader(asked) } });
    },
    (response) => receiveRange(response, asked, sink, () => transfer.sink.holdsWholeRange()),
    transfer.reportRetry,
    ports,
  );
}

export interface StatusRequest {
  href: string;
  headers: Record<string, string>;
  reportRetry: ReportRetry;
}

export function requestStatusWithRetries(
  request: StatusRequest,
  ports: RemotePorts,
): Promise<TransferResult<number>> {
  return sendWithRetries(
    request.href,
    (init) => ports.request(request.href, { ...init, ...ANONYMOUS, headers: request.headers }),
    async (response) => {
      if (!response.ok) return failureOfStatus(response);
      if (response.body !== null) await catchNetworkFailure(response.body.cancel(), undefined);
      return { kind: TransferEnd.Received, value: response.status };
    },
    request.reportRetry,
    ports,
  );
}
