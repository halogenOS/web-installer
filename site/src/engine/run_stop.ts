// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import {
  isStoredFilesUnavailable,
  unavailableReasonOf,
  type StoredFilesUnavailable,
} from "../store/stored_files_unavailable.ts";
import type { InstallFailure } from "../wasm/contract.ts";
import { failureOfUnavailableFiles, isInstallFailure, pageStopped, pageStoppedBy } from "./install_failure.ts";
import { isRecord } from "./posted_record.ts";
import { readThrownCause, thrownCauseOf, type ThrownCause } from "./reported_error.ts";

export const RunStopKind = {
  Failed: "failed",
  StoredFilesUnavailable: "stored_files_unavailable",
  Thrown: "thrown",
  WorkerFailed: "worker_failed",
} as const;

export type EngineRunStop =
  | { kind: typeof RunStopKind.Failed; failure: InstallFailure }
  | { kind: typeof RunStopKind.StoredFilesUnavailable; reason: StoredFilesUnavailable }
  | { kind: typeof RunStopKind.Thrown; cause: ThrownCause };

export type RunStop = EngineRunStop | { kind: typeof RunStopKind.WorkerFailed; report: string };

export function runStopOf(cause: unknown): EngineRunStop {
  const reason = unavailableReasonOf(cause);
  if (reason !== undefined) return { kind: RunStopKind.StoredFilesUnavailable, reason };
  if (isInstallFailure(cause)) return { kind: RunStopKind.Failed, failure: cause };
  return { kind: RunStopKind.Thrown, cause: thrownCauseOf(cause) };
}

export function failureOfRunStop(stop: RunStop): InstallFailure {
  switch (stop.kind) {
    case RunStopKind.Failed:
      return stop.failure;
    case RunStopKind.StoredFilesUnavailable:
      return failureOfUnavailableFiles(stop.reason);
    case RunStopKind.Thrown:
      return pageStoppedBy(stop.cause);
    case RunStopKind.WorkerFailed:
      return pageStopped(stop.report);
  }
}

export function readRunStop(value: unknown): EngineRunStop | undefined {
  if (!isRecord(value)) return undefined;
  const { kind, failure, reason, cause } = value;
  if (kind === RunStopKind.Failed && isInstallFailure(failure)) return { kind, failure };
  if (kind === RunStopKind.StoredFilesUnavailable && isStoredFilesUnavailable(reason)) return { kind, reason };
  if (kind !== RunStopKind.Thrown) return undefined;
  const thrown = readThrownCause(cause);
  return thrown === undefined ? undefined : { kind, cause: thrown };
}
