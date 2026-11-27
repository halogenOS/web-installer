// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { InstallFailure } from "../wasm/contract.ts";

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

export function sharedMemoryUnavailable(): InstallFailure {
  return {
    cause:
      "This browser does not give the page shared memory (cross-origin isolation), and the installer cannot build the images without it. Nothing was downloaded or stored.",
    nextStep: "Open this page in Firefox or Chromium, then try again.",
  };
}
