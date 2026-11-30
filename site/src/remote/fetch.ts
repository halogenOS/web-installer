// SPDX-License-Identifier: GPL-3.0-only
import type { PauseBeforeRetry, TransferResult } from "../wasm/contract.ts";
import { TransferEnd } from "../wasm/contract_constants.ts";
import { PARTIAL_CONTENT, rangeHeader, type ByteRange } from "./byte_range.ts";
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

export async function canReadByRange(
  href: string,
  pauseBeforeRetry: PauseBeforeRetry,
  reportRetry: ReportRetry,
  scheduler: AttemptScheduler,
): Promise<boolean> {
  const result = await requestStatusWithRetries(
    { href, headers: { Range: rangeHeader({ offset: 0, length: 1 }) }, reportRetry },
    networkPorts(pauseBeforeRetry, scheduler),
  );
  return result.kind === TransferEnd.Received && result.value === PARTIAL_CONTENT;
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
