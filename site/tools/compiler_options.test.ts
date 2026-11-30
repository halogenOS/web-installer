// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { compilerOptionsOf, includedPatternsOf } from "./compiler_options.ts";
import { tsconfigBesideModule } from "../test_fixtures/tsconfig_beside_module.ts";
import { tsconfigInFolderWith } from "../test_fixtures/tsconfig_folder.ts";

test("an include list comes back as written", (context) => {
  const include = ["src/**/*.ts", "src/**/*.vue"];
  assert.deepEqual(includedPatternsOf(tsconfigBesideModule(context, { include })), include);
});

test("a tsconfig without an include list is refused", (context) => {
  assert.throws(() => includedPatternsOf(tsconfigBesideModule(context, {})), /has no list of include patterns/);
});

test("an include list with a non-string entry is refused while TypeScript parses the file", (context) => {
  const tsconfig = tsconfigBesideModule(context, { include: ["src/**/*.ts", 1] });
  assert.throws(() => includedPatternsOf(tsconfig), /cannot be read: Compiler option 'include'/);
});

test("a folder without a tsconfig is refused", (context) => {
  const tsconfig = tsconfigInFolderWith(context, { "src/module.ts": "export {};\n" });
  assert.throws(() => compilerOptionsOf(tsconfig), /tsconfig\.json cannot be read: /);
});

test("a tsconfig with an option the compiler does not know is refused", (context) => {
  const tsconfig = tsconfigBesideModule(context, { compilerOptions: { optionTheCompilerDoesNotKnow: true } });
  assert.throws(() => compilerOptionsOf(tsconfig), /tsconfig\.json cannot be read: Unknown compiler option 'optionTheCompilerDoesNotKnow'/);
});
