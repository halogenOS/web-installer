// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { SITE_TSCONFIG } from "./compiler_options.ts";
import { exitCodeOfSuite } from "./test_run.ts";

process.exitCode = await exitCodeOfSuite(SITE_TSCONFIG, process.stdout, process.stderr);
