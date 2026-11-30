// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { failureOfUnavailableFiles, pageStoppedBy } from "../engine/install_failure.ts";
import type { ReportedError } from "../engine/reported_error.ts";
import { KeptDownloadsStateKind, type KeptDownloadsState } from "../install/kept_downloads_state.ts";
import type { InstallFailure } from "../wasm/contract.ts";
import { formatSize } from "./amounts.ts";

export const SENTENCE: {
  keptSize: (size: string) => string;
  deleteLabel: () => string;
  deleting: (size: string) => string;
  deletingUnsized: () => string;
  deleted: (size: string) => string;
  deletedUnsized: () => string;
  sizeFailed: () => string;
  deleteFailed: () => string;
} = {
  keptSize: (size) => `Stored files from earlier runs use ${size} in your browser.`,
  deleteLabel: () => `Delete all stored files`,
  deleting: (size) => `Deleting ${size} of stored files`,
  deletingUnsized: () => `Deleting stored files`,
  deleted: (size) => `Deleted ${size} of stored files. The next run downloads every file the release needs.`,
  deletedUnsized: () => `Stored files deleted. The next run downloads every file the release needs.`,
  sizeFailed: () => `The page could not read the size of the stored files.`,
  deleteFailed: () =>
    `The page could not delete every stored file. To delete them, clear the data of this site in your browser.`,
};

export const LineMark = {
  None: "none",
  Loader: "loader",
  Done: "done",
  Failed: "failed",
  Unavailable: "unavailable",
} as const;
export type LineMark = (typeof LineMark)[keyof typeof LineMark];

export const OFFERS_DELETION: Record<LineMark, boolean> = {
  [LineMark.None]: true,
  [LineMark.Loader]: false,
  [LineMark.Done]: false,
  [LineMark.Failed]: true,
  [LineMark.Unavailable]: false,
};

type LineView =
  | { mark: typeof LineMark.None; sentence: string; error: ReportedError | undefined }
  | { mark: typeof LineMark.Loader; sentence: string }
  | { mark: typeof LineMark.Done; sentence: string }
  | { mark: typeof LineMark.Failed; sentence: string; error: ReportedError; left: string | undefined }
  | { mark: typeof LineMark.Unavailable; failure: InstallFailure };

export function viewOf(state: KeptDownloadsState): LineView | undefined {
  switch (state.kind) {
    case KeptDownloadsStateKind.Reading:
    case KeptDownloadsStateKind.None:
      return undefined;
    case KeptDownloadsStateKind.Kept:
      return { mark: LineMark.None, sentence: SENTENCE.keptSize(formatSize(state.size)), error: undefined };
    case KeptDownloadsStateKind.SizeUnknown:
      return { mark: LineMark.None, sentence: SENTENCE.sizeFailed(), error: state.error };
    case KeptDownloadsStateKind.DeletingSized:
      return { mark: LineMark.Loader, sentence: SENTENCE.deleting(formatSize(state.size)) };
    case KeptDownloadsStateKind.DeletingUnsized:
      return { mark: LineMark.Loader, sentence: SENTENCE.deletingUnsized() };
    case KeptDownloadsStateKind.DeletedSized:
      return { mark: LineMark.Done, sentence: SENTENCE.deleted(formatSize(state.size)) };
    case KeptDownloadsStateKind.DeletedUnsized:
      return { mark: LineMark.Done, sentence: SENTENCE.deletedUnsized() };
    case KeptDownloadsStateKind.DeleteFailedSized:
      return {
        mark: LineMark.Failed,
        sentence: SENTENCE.deleteFailed(),
        error: state.error,
        left: SENTENCE.keptSize(formatSize(state.left)),
      };
    case KeptDownloadsStateKind.DeleteFailedUnsized:
      return { mark: LineMark.Failed, sentence: SENTENCE.deleteFailed(), error: state.error, left: undefined };
    case KeptDownloadsStateKind.Unavailable:
      return { mark: LineMark.Unavailable, failure: failureOfUnavailableFiles(state.reason) };
    case KeptDownloadsStateKind.Stopped:
      return { mark: LineMark.Unavailable, failure: pageStoppedBy(state.cause) };
  }
}
