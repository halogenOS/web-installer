// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import init, {
  install,
  pauseBeforeRetry,
  savePackage,
  sideloadPackage,
  sideloadSavedPackage,
} from "../wasm/web_installer_wasm.js";
import { runEngineWorker } from "./engine_worker.ts";
import { initEngineWith } from "./load_once.ts";

runEngineWorker(self, {
  init: initEngineWith(init),
  install,
  savePackage,
  sideloadPackage,
  sideloadSavedPackage,
  pauseBeforeRetry,
});
