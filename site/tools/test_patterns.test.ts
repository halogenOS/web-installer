// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { testPatternsOf } from "./test_patterns.ts";
import { tsconfigBesideModule } from "../test_fixtures/tsconfig_beside_module.ts";

test("each pattern of TypeScript files in the include list gives the pattern of the test files beside them", (context) => {
  const include = ["src/**/*.ts", "src/**/*.vue", "lint/**/*.ts", "vite.config.ts"];
  assert.deepEqual(testPatternsOf(tsconfigBesideModule(context, { include })), ["src/**/*.test.ts", "lint/**/*.test.ts"]);
});

test("an include list without a pattern of TypeScript files is refused", (context) => {
  const tsconfig = tsconfigBesideModule(context, { include: ["src/**/*.vue", "src/module.ts"] });
  assert.throws(() => testPatternsOf(tsconfig), /has no include pattern of TypeScript files/);
});

test("an include entry that neither ends in a pattern of TypeScript files nor names files without tests is refused", (context) => {
  const tsconfig = tsconfigBesideModule(context, { include: ["src/**/*"] });
  assert.throws(() => testPatternsOf(tsconfig), {
    message: `${tsconfig} has the include entry src/**/*, whose test files the test run cannot derive.`,
  });
});
