// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import init, { compressChunk } from "../wasm/web_installer_wasm.js";
import { runCompressionWorker } from "./compression_worker.ts";
import { loadOnce } from "./load_once.ts";

runCompressionWorker(self, { init: loadOnce(init), compressChunk });
