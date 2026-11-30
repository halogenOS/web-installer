// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  HttpStatus,
  bodyBrokenAfter,
  lostConnection,
  replyInTurn,
  sendRequests,
  servedFile,
  statusReply,
  type Reply,
  type SentRequest,
} from "../browser_doubles/web_requests.ts";
import type { AttemptArrival, PauseBeforeRetry, TransferFailure } from "../wasm/contract.ts";
import type { ByteRange } from "./byte_range.ts";
import { TransferEnd, TransferFailureKind } from "../wasm/contract_constants.ts";
import { AttemptLoad, RequestScheduler, type AttemptScheduler, type ScheduledWork } from "./request_scheduler.ts";
import {
  fetchRangeWithRetries,
  fetchWithRetries,
  requestStatusWithRetries,
  type BodySink,
  type RangeSink,
  type RemotePorts,
} from "./transfer.ts";

const FILE_HREF = "https://release.example/build/boot.img";
const FILE = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);

interface Network {
  ports: RemotePorts;
  sent: SentRequest[];
  waits: number[];
  failures: TransferFailure[];
}

// The engine decides the pauses. Each test hands the pause it wants for each kind of failure, and a kind without a
// pause ends the transfer.
function network(reply: Reply, pauses: Partial<Record<TransferFailure["kind"], number>>): Network {
  const sent: SentRequest[] = [];
  const waits: number[] = [];
  const failures: TransferFailure[] = [];
  const pauseBeforeRetry: PauseBeforeRetry = (failure) => {
    failures.push(failure);
    return pauses[failure.kind];
  };
  return {
    ports: {
      request: sendRequests(reply, sent),
      pauseBeforeRetry,
      wait: async (milliseconds) => {
        waits.push(milliseconds);
      },
      scheduler: new RequestScheduler(() => 0),
      now: () => 0,
    },
    sent,
    waits,
    failures,
  };
}

interface CollectedBody {
  sink: BodySink<number[]>;
  begun: () => number;
}

function collectBody(wanted = Infinity): CollectedBody {
  let bytes: number[] = [];
  let begun = 0;
  return {
    sink: {
      begin: () => {
        begun += 1;
        bytes = [];
      },
      chunk: (chunk) => {
        bytes.push(...chunk);
        return bytes.length < wanted;
      },
      end: async () => bytes,
    },
    begun: () => begun,
  };
}

interface CollectedRange {
  sink: RangeSink<number[]>;
  missingRange: () => ByteRange;
  lastAttempt: () => AttemptArrival | undefined;
}

function collectRange({ offset, length }: ByteRange): CollectedRange {
  const bytes: number[] = [];
  let lastAttempt: AttemptArrival | undefined;
  return {
    sink: {
      chunk: (chunk) => {
        bytes.push(...chunk);
        return bytes.length < length;
      },
      holdsWholeRange: () => bytes.length === length,
      end: async (attempt) => {
        lastAttempt = attempt;
        return bytes;
      },
    },
    missingRange: () => ({ offset: offset + bytes.length, length: length - bytes.length }),
    lastAttempt: () => lastAttempt,
  };
}

function partialAnswer(bytes: Uint8Array<ArrayBuffer>, headers: Record<string, string> = {}): Reply {
  return () => new Response(bytes, { status: HttpStatus.PartialContent, headers });
}

function recordLoads(scheduler: AttemptScheduler, loads: AttemptLoad[]): AttemptScheduler {
  return {
    run<R>(origin: string, work: ScheduledWork<R>): Promise<R> {
      return scheduler.run(origin, async (endRequest) => {
        const attempt = await work(endRequest);
        loads.push(attempt.load);
        return attempt;
      });
    },
  };
}

function methodsAndModes(sent: SentRequest[]): (string | undefined)[][] {
  return sent.map(({ init }) => [init.method, init.mode]);
}

test("a transfer asks without credentials and referrer, and returns what the sink makes of the whole body", async () => {
  const { ports, sent } = network(servedFile(FILE), {});
  const { sink } = collectBody();
  const result = await fetchWithRetries({ href: FILE_HREF, headers: () => ({}), sink, reportRetry: () => undefined }, ports);
  assert.deepEqual(result, { kind: TransferEnd.Received, value: [...FILE] });
  assert.deepEqual(
    sent.map(({ init }) => [init.method, init.mode, init.credentials, init.referrerPolicy]),
    [["GET", "cors", "omit", "no-referrer"]],
  );
});

test("a lost connection waits the pause given by the engine, reports the retry and asks again with headers read after it", async () => {
  const { ports, sent, waits } = network(replyInTurn(lostConnection, lostConnection, servedFile(FILE)), {
    [TransferFailureKind.Connection]: 30,
  });
  const { sink } = collectBody();
  const retries: number[] = [];
  const result = await fetchWithRetries(
    {
      href: FILE_HREF,
      headers: () => ({ "x-retries": String(retries.length) }),
      sink,
      reportRetry: (failedAttempts) => retries.push(failedAttempts),
    },
    ports,
  );
  assert.deepEqual(result, { kind: TransferEnd.Received, value: [...FILE] });
  assert.deepEqual(waits, [30]);
  assert.deepEqual(retries, [1]);
  assert.deepEqual(
    sent.map(({ init, headers }) => [init.method, headers.get("x-retries")]),
    [
      ["GET", "0"],
      ["HEAD", "0"],
      ["GET", "1"],
    ],
  );
});

test("a body that breaks counts as a lost connection, and the sink begins again with the next attempt", async () => {
  const { ports, failures } = network(replyInTurn(bodyBrokenAfter(FILE.slice(0, 3), HttpStatus.Ok), servedFile(FILE)), {
    [TransferFailureKind.Connection]: 0,
  });
  const body = collectBody();
  const result = await fetchWithRetries(
    { href: FILE_HREF, headers: () => ({}), sink: body.sink, reportRetry: () => undefined },
    ports,
  );
  assert.deepEqual(failures, [{ kind: TransferFailureKind.Connection }]);
  assert.equal(body.begun(), 2);
  assert.deepEqual(result, { kind: TransferEnd.Received, value: [...FILE] });
});

test("a status without a pause from the engine ends the transfer with the status and its retry-after", async () => {
  const { ports } = network(statusReply(HttpStatus.ServiceUnavailable, { "retry-after": "120" }), {});
  const { sink } = collectBody();
  const result = await fetchWithRetries({ href: FILE_HREF, headers: () => ({}), sink, reportRetry: () => undefined }, ports);
  assert.deepEqual(result, {
    kind: TransferEnd.Failed,
    failure: { kind: TransferFailureKind.Status, status: HttpStatus.ServiceUnavailable, retryAfter: "120" },
  });
});

test("a range transfer asks for its range, takes only a partial answer, and a whole file sent for a range is a status failure", async () => {
  const range = { offset: 2, length: 3 };
  const served = network(servedFile(FILE), {});
  const partial = await fetchRangeWithRetries(
    { href: FILE_HREF, range: () => range, sink: collectRange(range).sink, reportRetry: () => undefined },
    served.ports,
  );
  const whole = await fetchRangeWithRetries(
    { href: FILE_HREF, range: () => range, sink: collectRange(range).sink, reportRetry: () => undefined },
    network(statusReply(HttpStatus.Ok), {}).ports,
  );
  assert.deepEqual(partial, { kind: TransferEnd.Received, value: [3, 4, 5] });
  assert.deepEqual(
    served.sent.map(({ headers }) => headers.get("range")),
    ["bytes=2-4"],
  );
  assert.deepEqual(whole, {
    kind: TransferEnd.Failed,
    failure: { kind: TransferFailureKind.Status, status: HttpStatus.Ok, retryAfter: undefined },
  });
});

test("a partial body that ends before the whole range is a lost connection, and the retry asks only for the rest", async () => {
  const { ports, sent, failures } = network(replyInTurn(partialAnswer(FILE.slice(0, 2)), servedFile(FILE)), {
    [TransferFailureKind.Connection]: 0,
  });
  const range = collectRange({ offset: 0, length: 4 });
  const result = await fetchRangeWithRetries(
    { href: FILE_HREF, range: range.missingRange, sink: range.sink, reportRetry: () => undefined },
    ports,
  );
  assert.deepEqual(result, { kind: TransferEnd.Received, value: [1, 2, 3, 4] });
  assert.deepEqual(failures, [{ kind: TransferFailureKind.Connection }]);
  assert.deepEqual(
    sent.map(({ headers }) => headers.get("range")),
    ["bytes=0-3", "bytes=2-3"],
  );
});

test("a partial answer whose Content-Range names other bytes fails as a wrong range", async () => {
  const { ports } = network(partialAnswer(FILE.slice(4, 7), { "content-range": "bytes 4-6/8" }), {});
  const range = collectRange({ offset: 2, length: 3 });
  const result = await fetchRangeWithRetries(
    { href: FILE_HREF, range: range.missingRange, sink: range.sink, reportRetry: () => undefined },
    ports,
  );
  assert.deepEqual(result, {
    kind: TransferEnd.Failed,
    failure: { kind: TransferFailureKind.WrongRange, firstByte: 2, lastByte: 4, contentRange: "bytes 4-6/8" },
  });
});

// Known limitation: a host read across origins hides Content-Range unless it exposes the header, so the bytes of an
// answer without it cannot be checked.
test("a partial answer without Content-Range is taken as the range asked for", async () => {
  const { ports } = network(partialAnswer(FILE.slice(2, 5)), {});
  const range = collectRange({ offset: 2, length: 3 });
  const result = await fetchRangeWithRetries(
    { href: FILE_HREF, range: range.missingRange, sink: range.sink, reportRetry: () => undefined },
    ports,
  );
  assert.deepEqual(result, { kind: TransferEnd.Received, value: [3, 4, 5] });
});

test("a range ends with the bytes of the attempt that completed it and their time from its first byte", async () => {
  const { ports } = network(
    replyInTurn(bodyBrokenAfter(FILE.slice(0, 1), HttpStatus.PartialContent), servedFile(FILE)),
    { [TransferFailureKind.Connection]: 0 },
  );
  let clock = 0;
  const range = collectRange({ offset: 0, length: 4 });
  await fetchRangeWithRetries(
    { href: FILE_HREF, range: range.missingRange, sink: range.sink, reportRetry: () => undefined },
    { ...ports, now: () => (clock += 100) },
  );
  assert.deepEqual(range.lastAttempt(), { bytes: 3, milliseconds: 100 });
});

test("a sink that has all it needs ends the transfer and cancels the rest of the body", async () => {
  let cancelled = false;
  const endless: Reply = () =>
    new Response(
      new ReadableStream<Uint8Array<ArrayBuffer>>({
        pull: (controller) => {
          controller.enqueue(new Uint8Array([9, 9]));
        },
        cancel: () => {
          cancelled = true;
        },
      }),
      { status: HttpStatus.Ok },
    );
  const { sink } = collectBody(4);
  const result = await fetchWithRetries(
    { href: FILE_HREF, headers: () => ({}), sink, reportRetry: () => undefined },
    network(endless, {}).ports,
  );
  assert.deepEqual(result, { kind: TransferEnd.Received, value: [9, 9, 9, 9] });
  assert.equal(cancelled, true);
});

test("a GET that fails where a no-cors HEAD reaches the host counts as refused across origins, which without a pause from the engine ends the transfer", async () => {
  const { ports, sent, failures } = network(replyInTurn(lostConnection, statusReply(HttpStatus.Ok), lostConnection), {});
  const { sink } = collectBody();
  const result = await fetchWithRetries({ href: FILE_HREF, headers: () => ({}), sink, reportRetry: () => undefined }, ports);
  assert.deepEqual(result, { kind: TransferEnd.Failed, failure: { kind: TransferFailureKind.CrossOriginRefused } });
  assert.deepEqual(failures, [{ kind: TransferFailureKind.CrossOriginRefused }]);
  assert.deepEqual(methodsAndModes(sent), [
    ["GET", "cors"],
    ["HEAD", "no-cors"],
    ["GET", "cors"],
  ]);
});

test("a refusal across origins tells the scheduler that the request reached the host, and a lost connection tells it of a failed request", async () => {
  const refused = network(replyInTurn(lostConnection, statusReply(HttpStatus.Ok), lostConnection), {});
  const lost = network(replyInTurn(lostConnection, lostConnection, servedFile(FILE)), {
    [TransferFailureKind.Connection]: 0,
  });
  const loads: AttemptLoad[][] = [];
  for (const { ports } of [refused, lost]) {
    const attemptLoads: AttemptLoad[] = [];
    loads.push(attemptLoads);
    await fetchWithRetries(
      { href: FILE_HREF, headers: () => ({}), sink: collectBody().sink, reportRetry: () => undefined },
      { ...ports, scheduler: recordLoads(ports.scheduler, attemptLoads) },
    );
  }
  assert.deepEqual(loads, [
    [AttemptLoad.ReachedHost],
    [AttemptLoad.RequestFailed, AttemptLoad.Delivered],
  ]);
});

test("a lost connection without a pause from the engine is a fault of the engine", async () => {
  const { ports } = network(lostConnection, {});
  const { sink } = collectBody();
  await assert.rejects(
    fetchWithRetries({ href: FILE_HREF, headers: () => ({}), sink, reportRetry: () => undefined }, ports),
    /no pause for a connection that failed/,
  );
});

test("a status request returns the status of an ok answer and the failure of any other", async () => {
  const ok = await requestStatusWithRetries(
    { href: FILE_HREF, headers: { Range: "bytes=0-0" }, reportRetry: () => undefined },
    network(servedFile(FILE), {}).ports,
  );
  const missing = await requestStatusWithRetries(
    { href: FILE_HREF, headers: {}, reportRetry: () => undefined },
    network(statusReply(HttpStatus.NotFound), {}).ports,
  );
  assert.deepEqual(ok, { kind: TransferEnd.Received, value: HttpStatus.PartialContent });
  assert.deepEqual(missing, {
    kind: TransferEnd.Failed,
    failure: { kind: TransferFailureKind.Status, status: HttpStatus.NotFound, retryAfter: undefined },
  });
});
