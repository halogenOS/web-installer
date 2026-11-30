// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { tsconfigInFolderWith } from "../test_fixtures/tsconfig_folder.ts";
import { modulesLoadedBy } from "./runtime_imports.ts";

const TSCONFIG = {
  "tsconfig.json": JSON.stringify({
    compilerOptions: {
      module: "ESNext",
      moduleResolution: "bundler",
      allowImportingTsExtensions: true,
      verbatimModuleSyntax: true,
      isolatedModules: true,
      noEmit: true,
    },
  }),
};

const LIBRARY = {
  "node_modules/library/package.json": JSON.stringify({ name: "library", types: "index.ts" }),
  "node_modules/library/index.ts": "export const value = 1;\n",
};

test("the walk follows imports, re-exports and dynamic imports of TypeScript modules, and skips type-only imports and re-exports, declarations, JSON and libraries", (context) => {
  const tsconfig = tsconfigInFolderWith(context, {
    ...TSCONFIG,
    ...LIBRARY,
    "entry.ts": [
      'import type { Shape } from "./typed.ts";',
      'import { type Inline } from "./inline_typed.ts";',
      'import { generated } from "./generated.js";',
      'import data from "./data.json" with { type: "json" };',
      'import { value } from "library";',
      'export { reexported } from "./reexported.ts";',
      'export type { Reexported } from "./type_reexported.ts";',
      'export const loaded = () => import("./loaded_later.ts");',
      "const local = 1;",
      "export { local };",
      "",
    ].join("\n"),
    "typed.ts": 'import "./only_typed.ts";\nexport interface Shape { size: number }\n',
    "only_typed.ts": "export {};\n",
    "inline_typed.ts": "export interface Inline { size: number }\n",
    "type_reexported.ts": 'import "./under_type_reexported.ts";\nexport interface Reexported { size: number }\n',
    "under_type_reexported.ts": "export {};\n",
    "generated.d.ts": "export declare const generated: number;\n",
    "data.json": "{}\n",
    "reexported.ts": 'import "./under_reexported.ts";\nexport const reexported = 1;\n',
    "under_reexported.ts": "export {};\n",
    "loaded_later.ts": "export {};\n",
  });
  assert.deepEqual(modulesLoadedBy(tsconfig, "entry.ts"), [
    "entry.ts",
    "inline_typed.ts",
    "loaded_later.ts",
    "reexported.ts",
    "under_reexported.ts",
  ]);
});

test("the walk lists each module of a cycle and of a diamond once", (context) => {
  const tsconfig = tsconfigInFolderWith(context, {
    ...TSCONFIG,
    "entry.ts": 'import "./left.ts";\nimport "./right.ts";\n',
    "left.ts": 'import "./bottom.ts";\n',
    "right.ts": 'import "./bottom.ts";\n',
    "bottom.ts": 'import "./entry.ts";\n',
  });
  assert.deepEqual(modulesLoadedBy(tsconfig, "entry.ts"), ["bottom.ts", "entry.ts", "left.ts", "right.ts"]);
});

test("the walk refuses an entry that it cannot read", (context) => {
  const tsconfig = tsconfigInFolderWith(context, { ...TSCONFIG, "other.ts": "export {};\n" });
  assert.throws(() => modulesLoadedBy(tsconfig, "entry.ts"), /cannot read .*entry\.ts/);
});

test("the walk refuses a dynamic import whose module name is not a string literal", (context) => {
  const tsconfig = tsconfigInFolderWith(context, {
    ...TSCONFIG,
    "entry.ts": 'const name = "./loaded_later.ts";\nexport const loaded = () => import(name);\n',
    "loaded_later.ts": "export {};\n",
  });
  assert.throws(() => modulesLoadedBy(tsconfig, "entry.ts"), /whose name is not a string literal/);
});

test("the walk refuses an import of a module of another kind than TypeScript, declarations or JSON", (context) => {
  const tsconfig = tsconfigInFolderWith(context, {
    ...TSCONFIG,
    "entry.ts": 'import "./module.mts";\n',
    "module.mts": "export {};\n",
  });
  assert.throws(() => modulesLoadedBy(tsconfig, "entry.ts"), /module\.mts, whose kind \.mts/);
});

test("the walk refuses an import that does not resolve", (context) => {
  const tsconfig = tsconfigInFolderWith(context, { ...TSCONFIG, "entry.ts": 'import "./missing.ts";\n' });
  assert.throws(() => modulesLoadedBy(tsconfig, "entry.ts"), /cannot resolve \.\/missing\.ts/);
});
