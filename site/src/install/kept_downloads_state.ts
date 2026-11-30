// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { computed, shallowRef } from "vue";
import { thrownCauseOf, type ReportedError, type ThrownCause } from "../engine/reported_error.ts";
import type { StoredFilesUnavailable } from "../store/stored_files_unavailable.ts";
import {
  DeletionEnd,
  KeptSizeKind,
  deleteKeptDownloads,
  readKeptSize,
  type KeptDeletion,
  type KeptSize,
} from "../store/kept_downloads.ts";

export const KeptDownloadsStateKind = {
  Reading: "reading",
  None: "none",
  Kept: "kept",
  SizeUnknown: "size_unknown",
  DeletingSized: "deleting_sized",
  DeletingUnsized: "deleting_unsized",
  DeletedSized: "deleted_sized",
  DeletedUnsized: "deleted_unsized",
  DeleteFailedSized: "delete_failed_sized",
  DeleteFailedUnsized: "delete_failed_unsized",
  Unavailable: "unavailable",
  Stopped: "stopped",
} as const;

export type KeptDownloadsState =
  | { kind: typeof KeptDownloadsStateKind.Reading }
  | { kind: typeof KeptDownloadsStateKind.None }
  | { kind: typeof KeptDownloadsStateKind.Kept; size: number }
  | { kind: typeof KeptDownloadsStateKind.SizeUnknown; error: ReportedError }
  | { kind: typeof KeptDownloadsStateKind.DeletingSized; size: number }
  | { kind: typeof KeptDownloadsStateKind.DeletingUnsized }
  | { kind: typeof KeptDownloadsStateKind.DeletedSized; size: number }
  | { kind: typeof KeptDownloadsStateKind.DeletedUnsized }
  | { kind: typeof KeptDownloadsStateKind.DeleteFailedSized; error: ReportedError; left: number }
  | { kind: typeof KeptDownloadsStateKind.DeleteFailedUnsized; error: ReportedError }
  | { kind: typeof KeptDownloadsStateKind.Unavailable; reason: StoredFilesUnavailable }
  | { kind: typeof KeptDownloadsStateKind.Stopped; cause: ThrownCause };

function stateOfSize(size: KeptSize): KeptDownloadsState {
  switch (size.kind) {
    case KeptSizeKind.Kept:
      return { kind: KeptDownloadsStateKind.Kept, size: size.size };
    case KeptSizeKind.None:
      return { kind: KeptDownloadsStateKind.None };
    case KeptSizeKind.Unknown:
      return { kind: KeptDownloadsStateKind.SizeUnknown, error: size.error };
    case KeptSizeKind.Unavailable:
      return { kind: KeptDownloadsStateKind.Unavailable, reason: size.reason };
  }
}

function sizeShownBy(state: KeptDownloadsState): number | undefined {
  if (state.kind === KeptDownloadsStateKind.Kept) return state.size;
  if (state.kind === KeptDownloadsStateKind.DeleteFailedSized) return state.left;
  return undefined;
}

function deletingState(size: number | undefined): KeptDownloadsState {
  return size === undefined
    ? { kind: KeptDownloadsStateKind.DeletingUnsized }
    : { kind: KeptDownloadsStateKind.DeletingSized, size };
}

function deletedState(size: number | undefined): KeptDownloadsState {
  return size === undefined
    ? { kind: KeptDownloadsStateKind.DeletedUnsized }
    : { kind: KeptDownloadsStateKind.DeletedSized, size };
}

function stateAfterDeletion(deletion: KeptDeletion, size: number | undefined): KeptDownloadsState {
  if (deletion.kind === DeletionEnd.Deleted) return deletedState(size);
  if (deletion.kind === DeletionEnd.Unavailable) return { kind: KeptDownloadsStateKind.Unavailable, reason: deletion.reason };
  const { error, left } = deletion;
  switch (left.kind) {
    case KeptSizeKind.None:
      return deletedState(size);
    case KeptSizeKind.Kept:
      return { kind: KeptDownloadsStateKind.DeleteFailedSized, error, left: left.size };
    case KeptSizeKind.Unknown:
      return { kind: KeptDownloadsStateKind.DeleteFailedUnsized, error };
  }
}

async function showPageStoppedOnDefect(
  show: (next: KeptDownloadsState) => void,
  step: () => Promise<void>,
): Promise<void> {
  try {
    await step();
  } catch (cause) {
    show({ kind: KeptDownloadsStateKind.Stopped, cause: thrownCauseOf(cause) });
    throw cause;
  }
}

export function useKeptDownloads() {
  const state = shallowRef<KeptDownloadsState>({ kind: KeptDownloadsStateKind.Reading });
  let latestStep = 0;

  function showWhileLatest(): (next: KeptDownloadsState) => void {
    latestStep += 1;
    const step = latestStep;
    return (next) => {
      if (step === latestStep) state.value = next;
    };
  }

  async function read(): Promise<void> {
    const show = showWhileLatest();
    await showPageStoppedOnDefect(show, async () => {
      show(stateOfSize(await readKeptSize()));
    });
  }

  async function remove(): Promise<void> {
    const show = showWhileLatest();
    let size = sizeShownBy(state.value);
    show(deletingState(size));
    await showPageStoppedOnDefect(show, async () => {
      const deletion = await deleteKeptDownloads((before) => {
        size = before.kind === KeptSizeKind.Kept ? before.size : undefined;
        show(deletingState(size));
      });
      show(stateAfterDeletion(deletion, size));
    });
  }

  const deleting = computed(
    () =>
      state.value.kind === KeptDownloadsStateKind.DeletingSized ||
      state.value.kind === KeptDownloadsStateKind.DeletingUnsized,
  );

  return { state, deleting, read, remove };
}
