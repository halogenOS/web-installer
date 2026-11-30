// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { TestContext } from "node:test";
import { tsconfigInFolderWith } from "./tsconfig_folder.ts";

interface TsconfigFixture {
  readonly include?: readonly (string | number)[];
  readonly compilerOptions?: Readonly<Record<string, boolean>>;
}

export function tsconfigBesideModule(context: TestContext, config: TsconfigFixture): string {
  return tsconfigInFolderWith(context, { "tsconfig.json": JSON.stringify(config), "src/module.ts": "export {};\n" });
}
