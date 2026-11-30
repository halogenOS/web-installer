// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import path from "node:path";
import ts from "typescript";
import { compilerOptionsOf } from "../tools/compiler_options.ts";

function readModule(file: string): string {
  const text = ts.sys.readFile(file);
  if (text === undefined) throw new Error(`The lint configuration cannot read ${file}, a module it walks.`);
  return text;
}

function moduleNameOf(specifier: ts.Expression | undefined, file: string): string {
  if (specifier === undefined || !ts.isStringLiteral(specifier)) {
    throw new Error(`${file} imports a module whose name is not a string literal, which the lint configuration cannot follow.`);
  }
  return specifier.text;
}

// Under verbatimModuleSyntax, only an import or export with a type-only clause is erased, and every other one loads its
// module: https://www.typescriptlang.org/tsconfig/#verbatimModuleSyntax (read 2026-11-29).
function modulesImportedAtRuntime(file: string): string[] {
  const imported: string[] = [];
  const visit = (node: ts.Node): void => {
    if (ts.isImportDeclaration(node)) {
      if (node.importClause?.isTypeOnly !== true) imported.push(moduleNameOf(node.moduleSpecifier, file));
    } else if (ts.isExportDeclaration(node)) {
      if (node.moduleSpecifier !== undefined && !node.isTypeOnly) imported.push(moduleNameOf(node.moduleSpecifier, file));
    } else {
      if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) {
        imported.push(moduleNameOf(node.arguments[0], file));
      }
      ts.forEachChild(node, visit);
    }
  };
  visit(ts.createSourceFile(file, readModule(file), ts.ScriptTarget.Latest));
  return imported;
}

function hasRuntimeImports({ extension, resolvedFileName }: ts.ResolvedModuleFull, file: string): boolean {
  if (extension === ts.Extension.Ts) return true;
  if (extension === ts.Extension.Dts || extension === ts.Extension.Json) return false;
  throw new Error(`${file} imports ${resolvedFileName}, whose kind ${extension} the lint configuration cannot follow.`);
}

export function modulesLoadedBy(tsconfig: string, entry: string): string[] {
  const options = compilerOptionsOf(tsconfig);
  const root = path.dirname(tsconfig);
  const loaded = new Set<string>();
  const waiting = [path.join(root, entry)];
  for (const file of waiting) {
    if (loaded.has(file)) continue;
    loaded.add(file);
    for (const imported of modulesImportedAtRuntime(file)) {
      const { resolvedModule } = ts.resolveModuleName(imported, file, options, ts.sys);
      if (resolvedModule === undefined) {
        throw new Error(`The lint configuration cannot resolve ${imported}, which ${file} imports.`);
      }
      if (resolvedModule.isExternalLibraryImport !== true && hasRuntimeImports(resolvedModule, file)) {
        waiting.push(resolvedModule.resolvedFileName);
      }
    }
  }
  return [...loaded].map((file) => path.relative(root, file)).sort();
}
