// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { includedPatternsOf } from "./compiler_options.ts";

const TYPESCRIPT_EXTENSION = ".ts";
const TEST_EXTENSION = ".test.ts";
const VUE_EXTENSION = ".vue";
const TYPESCRIPT_FILES = `*${TYPESCRIPT_EXTENSION}`;
const TEST_FILES = `*${TEST_EXTENSION}`;
const WILDCARD = /[*?]/;

function namesFilesWithoutTests(entry: string): boolean {
  const oneTypeScriptFile = entry.endsWith(TYPESCRIPT_EXTENSION) && !WILDCARD.test(entry);
  return entry.endsWith(VUE_EXTENSION) || (oneTypeScriptFile && !entry.endsWith(TEST_EXTENSION));
}

function testPatternsOfEntry(tsconfig: string, entry: string): string[] {
  if (entry.endsWith(TYPESCRIPT_FILES)) return [entry.slice(0, -TYPESCRIPT_FILES.length) + TEST_FILES];
  if (namesFilesWithoutTests(entry)) return [];
  throw new Error(`${tsconfig} has the include entry ${entry}, whose test files the test run cannot derive.`);
}

export function testPatternsOf(tsconfig: string): string[] {
  const patterns = includedPatternsOf(tsconfig).flatMap((entry) => testPatternsOfEntry(tsconfig, entry));
  if (patterns.length === 0) throw new Error(`${tsconfig} has no include pattern of TypeScript files.`);
  return patterns;
}
