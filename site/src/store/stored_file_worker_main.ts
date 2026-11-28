// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { runStoredFileWorker } from "./stored_file_worker.ts";
import { fileHandlesOfThisWorker } from "./worker_file_handles.ts";

runStoredFileWorker(self, fileHandlesOfThisWorker);
