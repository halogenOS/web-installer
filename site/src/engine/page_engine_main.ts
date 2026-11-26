// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { compileRemoteModule } from "../remote/fetch.ts";
import engineFile from "../wasm/web_installer_wasm_bg.wasm?url";
import init, {
  listReleases,
  pauseBeforeRetry,
  phoneProblemFailure,
  saveDialogFailure,
} from "../wasm/web_installer_wasm.js";
import { initEngineWith, loadEngineOnce, loadOnce } from "./load_once.ts";
import { PageEngine } from "./page_engine.ts";

const compileEngine = loadOnce(() => compileRemoteModule(engineFile));

export const pageEngine = new PageEngine({
  compileEngine,
  init: loadEngineOnce(compileEngine, initEngineWith(init)),
  listReleases,
  pauseBeforeRetry,
  phoneProblemFailure,
  saveDialogFailure,
});
