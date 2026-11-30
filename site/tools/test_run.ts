// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import path from "node:path";
import type { Writable } from "node:stream";
import { run } from "node:test";
import { spec } from "node:test/reporters";
import { testPatternsOf } from "./test_patterns.ts";

const TestRunEnd = {
  Passed: "passed",
  Failed: "failed",
  NoTests: "no_tests",
} as const;
type TestRunEnd = (typeof TestRunEnd)[keyof typeof TestRunEnd];

const EXIT_CODE_OF: Record<TestRunEnd, number> = {
  [TestRunEnd.Passed]: 0,
  [TestRunEnd.Failed]: 1,
  [TestRunEnd.NoTests]: 1,
};

function endOf(tests: number, success: boolean): TestRunEnd {
  if (tests === 0) return TestRunEnd.NoTests;
  return success ? TestRunEnd.Passed : TestRunEnd.Failed;
}

function endOfRun(cwd: string, globPatterns: readonly string[], report: Writable): Promise<TestRunEnd> {
  return new Promise((ended) => {
    run({ cwd, globPatterns, concurrency: true })
      .on("test:summary", ({ file, counts, success }) => {
        if (file === undefined) ended(endOf(counts.tests, success));
      })
      .compose(new spec())
      .pipe(report);
  });
}

export async function exitCodeOfSuite(tsconfig: string, report: Writable, problems: Writable): Promise<number> {
  const globPatterns = testPatternsOf(tsconfig);
  const end = await endOfRun(path.dirname(tsconfig), globPatterns, report);
  if (end === TestRunEnd.NoTests) problems.write(`No test file matches ${globPatterns.join(", ")}.\n`);
  return EXIT_CODE_OF[end];
}
