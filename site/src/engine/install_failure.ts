// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { StoredFilesUnavailable } from "../store/stored_files_unavailable.ts";
import type { InstallFailure } from "../wasm/contract.ts";
import { textOfThrownCause, type ThrownCause } from "./reported_error.ts";

export function isInstallFailure(value: unknown): value is InstallFailure {
  return (
    typeof value === "object" &&
    value !== null &&
    "cause" in value &&
    typeof value.cause === "string" &&
    "nextStep" in value &&
    typeof value.nextStep === "string"
  );
}

export function pageStopped(report: string): InstallFailure {
  return {
    cause: `The page stopped. The browser reports: ${report}`,
    nextStep:
      "Reload the page, then run the install again. If this happens again, report this text to us.",
  };
}

export function pageStoppedBy(cause: ThrownCause): InstallFailure {
  return pageStopped(textOfThrownCause(cause));
}

export function sharedMemoryUnavailable(): InstallFailure {
  return {
    cause:
      "This browser does not give the page shared memory (cross-origin isolation), and the installer cannot build the images without it. Nothing was downloaded or stored.",
    nextStep: "Open this page in Firefox or Chromium, then try again.",
  };
}

export function storageRefused(): InstallFailure {
  return {
    cause:
      "The page cannot install a release in any way, because this browser does not let it store files in this window.",
    nextStep:
      "If you use a private window, open this page in a normal one. When this browser blocks the data of this site, allow the data and reload this page.",
  };
}

const FAILURE_OF_UNAVAILABLE_FILES: Record<StoredFilesUnavailable, () => InstallFailure> = {
  [StoredFilesUnavailable.NoSharedMemory]: sharedMemoryUnavailable,
  [StoredFilesUnavailable.StorageRefused]: storageRefused,
};

export function failureOfUnavailableFiles(reason: StoredFilesUnavailable): InstallFailure {
  return FAILURE_OF_UNAVAILABLE_FILES[reason]();
}
