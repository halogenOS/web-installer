// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { pageStoppedBy, sharedMemoryUnavailable, storageRefused } from "../engine/install_failure.ts";
import { thrownCauseOf } from "../engine/reported_error.ts";
import { KeptDownloadsStateKind } from "../install/kept_downloads_state.ts";
import { StoredFilesUnavailable } from "../store/stored_files_unavailable.ts";
import { LineMark, viewOf } from "./kept_downloads_line_view.ts";

test("stored files unavailable for each reason show the failure of that reason", () => {
  assert.deepEqual(
    [
      viewOf({ kind: KeptDownloadsStateKind.Unavailable, reason: StoredFilesUnavailable.StorageRefused }),
      viewOf({ kind: KeptDownloadsStateKind.Unavailable, reason: StoredFilesUnavailable.NoSharedMemory }),
    ],
    [
      { mark: LineMark.Unavailable, failure: storageRefused() },
      { mark: LineMark.Unavailable, failure: sharedMemoryUnavailable() },
    ],
  );
});

test("a stopped line shows the stopped page with the text of its cause", () => {
  const cause = thrownCauseOf(new TypeError("The locks of the page broke."));
  assert.deepEqual(viewOf({ kind: KeptDownloadsStateKind.Stopped, cause }), { mark: LineMark.Unavailable, failure: pageStoppedBy(cause) });
});
