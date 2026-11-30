// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { InstallFailure } from "../wasm/contract.ts";
import type { SavedZip } from "./install_flow.ts";

export const ZipHandoffKind = {
  /** The page holds the zip and can send it to the recovery over USB, or save it for `adb sideload`. */
  OverUsb: "over_usb",
  /** The page holds the zip but cannot reach the phone over USB, so it only saves it for `adb sideload`. */
  SavedForAdb: "saved_for_adb",
  /** The browser already saved the zip as a download, so `adb sideload` sends it from there. */
  DownloadedForAdb: "downloaded_for_adb",
} as const;
export type ZipHandoffKind = (typeof ZipHandoffKind)[keyof typeof ZipHandoffKind];

/** How the saved zip of a run reaches the recovery of the phone. */
export type ZipHandoff =
  | { kind: typeof ZipHandoffKind.OverUsb | typeof ZipHandoffKind.SavedForAdb; storedZip: File }
  | { kind: typeof ZipHandoffKind.DownloadedForAdb };

export function zipHandoffOf({ storedZip }: SavedZip, usbProblem: InstallFailure | undefined): ZipHandoff {
  if (storedZip === undefined) return { kind: ZipHandoffKind.DownloadedForAdb };
  return { kind: usbProblem === undefined ? ZipHandoffKind.OverUsb : ZipHandoffKind.SavedForAdb, storedZip };
}
