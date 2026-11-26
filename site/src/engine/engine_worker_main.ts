// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import init, { install, pauseBeforeRetry, savePackage } from "../wasm/web_installer_wasm.js";
import { runEngineWorker } from "./engine_worker.ts";
import { loadEngineOnce } from "./load_once.ts";

runEngineWorker(self, { init: loadEngineOnce(init), install, savePackage, pauseBeforeRetry });
