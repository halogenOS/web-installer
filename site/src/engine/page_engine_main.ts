// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import init, {
  listReleases,
  pauseBeforeRetry,
  phoneProblemFailure,
  saveDialogFailure,
} from "../wasm/web_installer_wasm.js";
import { loadEngineOnce } from "./load_once.ts";
import { PageEngine } from "./page_engine.ts";

export const pageEngine = new PageEngine({
  init: loadEngineOnce(init),
  listReleases,
  pauseBeforeRetry,
  phoneProblemFailure,
  saveDialogFailure,
});
