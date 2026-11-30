// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { fileURLToPath } from "node:url";
import ts from "typescript";

export const SITE_TSCONFIG = fileURLToPath(new URL("../tsconfig.json", import.meta.url));

function messagesOf(problems: readonly ts.Diagnostic[]): string {
  return problems
    .map(({ messageText }) => ts.flattenDiagnosticMessageText(messageText, ts.sys.newLine))
    .join(ts.sys.newLine);
}

function isPatternList(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((pattern) => typeof pattern === "string");
}

function parsedConfigOf(tsconfig: string): ts.ParsedCommandLine {
  const parsed = ts.getParsedCommandLineOfConfigFile(tsconfig, undefined, {
    ...ts.sys,
    onUnRecoverableConfigFileDiagnostic: (problem) => {
      throw new Error(`${tsconfig} cannot be read: ${messagesOf([problem])}`);
    },
  });
  if (parsed === undefined) throw new Error(`${tsconfig} cannot be read.`);
  if (parsed.errors.length > 0) throw new Error(`${tsconfig} cannot be read: ${messagesOf(parsed.errors)}`);
  return parsed;
}

export function compilerOptionsOf(tsconfig: string): ts.CompilerOptions {
  return parsedConfigOf(tsconfig).options;
}

export function includedPatternsOf(tsconfig: string): string[] {
  const raw: unknown = parsedConfigOf(tsconfig).raw;
  const include = typeof raw === "object" && raw !== null && "include" in raw ? raw.include : undefined;
  if (!isPatternList(include)) throw new Error(`${tsconfig} has no list of include patterns.`);
  return include;
}
