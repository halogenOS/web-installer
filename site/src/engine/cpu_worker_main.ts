// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import init, { compressChunk, runCpuJob } from "../wasm/web_installer_wasm.js";
import { runCpuWorker } from "./cpu_worker.ts";
import { loadOnce } from "./load_once.ts";

runCpuWorker(self, { init: loadOnce(init), compressChunk, runCpuJob });
