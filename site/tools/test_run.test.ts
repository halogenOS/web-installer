// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { writeFileSync } from "node:fs";
import path from "node:path";
import { test, type TestContext } from "node:test";
import { tsconfigBesideModule } from "../test_fixtures/tsconfig_beside_module.ts";
import { tsconfigInFolderWith } from "../test_fixtures/tsconfig_folder.ts";

const SOURCES = { include: ["src/**/*.ts"] };
const TEST_RUN_MODULE = new URL("test_run.ts", import.meta.url).href;

interface SuiteRunOfItsOwn {
  readonly exitCode: number | null;
  readonly problems: string;
}

function tsconfigWithTest(context: TestContext, body: string): string {
  return tsconfigInFolderWith(context, {
    "tsconfig.json": JSON.stringify(SOURCES),
    "src/module.test.ts": `import { test } from "node:test";\ntest("the fixture", () => {${body}});\n`,
  });
}

function entryRunningSuite(tsconfig: string): string {
  const entry = path.join(path.dirname(tsconfig), "run_suite.mjs");
  writeFileSync(
    entry,
    [
      'import { PassThrough } from "node:stream";',
      `import { exitCodeOfSuite } from ${JSON.stringify(TEST_RUN_MODULE)};`,
      "process.exitCode = await exitCodeOfSuite(process.argv[2], new PassThrough().resume(), process.stderr);",
    ].join("\n"),
  );
  return entry;
}

function suiteRunOfItsOwn(tsconfig: string): Promise<SuiteRunOfItsOwn> {
  const env = { ...process.env };
  delete env.NODE_TEST_CONTEXT;
  return new Promise((ended) => {
    const child = execFile(
      process.execPath,
      [entryRunningSuite(tsconfig), tsconfig],
      { env },
      (_failureReadAsExitCode, _emptyOutput, problems) => {
        ended({ exitCode: child.exitCode, problems });
      },
    );
  });
}

test("an include list that matches no test file exits with 1 and names the patterns", async (context) => {
  const tsconfig = tsconfigBesideModule(context, SOURCES);
  assert.deepEqual(await suiteRunOfItsOwn(tsconfig), {
    exitCode: 1,
    problems: "No test file matches src/**/*.test.ts.\n",
  });
});

test("one failing test file exits with 1", async (context) => {
  const tsconfig = tsconfigWithTest(context, 'throw new Error("The fixture fails.");');
  assert.deepEqual(await suiteRunOfItsOwn(tsconfig), { exitCode: 1, problems: "" });
});

test("one passing test file exits with 0", async (context) => {
  const tsconfig = tsconfigWithTest(context, "");
  assert.deepEqual(await suiteRunOfItsOwn(tsconfig), { exitCode: 0, problems: "" });
});
