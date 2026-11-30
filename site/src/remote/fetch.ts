// SPDX-License-Identifier: GPL-3.0-only
import type { PauseBeforeRetry, TransferResult } from "../wasm/contract.ts";
import { TransferEnd } from "../wasm/contract_constants.ts";
import type { ByteRange } from "./byte_range.ts";
import {
  fetchRangeWithRetries,
  fetchWithRetries,
  requestStatusWithRetries,
  type RangeSink,
  type RemotePorts,
  type RemoteTransfer,
  type ReportRetry,
} from "./transfer.ts";
import { monotonicMilliseconds, type AttemptScheduler } from "./request_scheduler.ts";

function waitFor(milliseconds: number): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, milliseconds);
  });
}

function networkPorts(pauseBeforeRetry: PauseBeforeRetry, scheduler: AttemptScheduler): RemotePorts {
  return {
    request: (href, init) => fetch(href, init),
    pauseBeforeRetry,
    wait: waitFor,
    scheduler,
    now: monotonicMilliseconds,
  };
}

export function compileRemoteModule(href: string): Promise<WebAssembly.Module> {
  return WebAssembly.compileStreaming(fetch(href));
}

export function fetchRemote<T>(
  transfer: RemoteTransfer<T>,
  pauseBeforeRetry: PauseBeforeRetry,
  scheduler: AttemptScheduler,
): Promise<TransferResult<T>> {
  return fetchWithRetries(transfer, networkPorts(pauseBeforeRetry, scheduler));
}

export function fetchRemoteRange<T>(
  href: string,
  missingRange: () => ByteRange,
  sink: RangeSink<T>,
  reportRetry: ReportRetry,
  pauseBeforeRetry: PauseBeforeRetry,
  scheduler: AttemptScheduler,
): Promise<TransferResult<T>> {
  return fetchRangeWithRetries(
    { href, range: missingRange, sink, reportRetry },
    networkPorts(pauseBeforeRetry, scheduler),
  );
}

export async function readByteByRange(
  href: string,
  offset: number,
  pauseBeforeRetry: PauseBeforeRetry,
  reportRetry: ReportRetry,
  scheduler: AttemptScheduler,
): Promise<number | undefined> {
  let byte: number | undefined;
  const sink: RangeSink<number | undefined> = {
    chunk: (bytes) => {
      byte = bytes[0];
      return byte === undefined;
    },
    holdsWholeRange: () => byte !== undefined,
    end: () => Promise.resolve(byte),
  };
  const result = await fetchRemoteRange(href, () => ({ offset, length: 1 }), sink, reportRetry, pauseBeforeRetry, scheduler);
  return result.kind === TransferEnd.Received ? result.value : undefined;
}

export async function canDownload(
  href: string,
  pauseBeforeRetry: PauseBeforeRetry,
  reportRetry: ReportRetry,
  scheduler: AttemptScheduler,
): Promise<boolean> {
  const result = await requestStatusWithRetries(
    { href, headers: {}, reportRetry },
    networkPorts(pauseBeforeRetry, scheduler),
  );
  return result.kind === TransferEnd.Received;
}
