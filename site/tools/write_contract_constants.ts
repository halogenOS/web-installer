// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { SITE_TSCONFIG, compilerOptionsOf } from "./compiler_options.ts";

const DECLARATIONS = fileURLToPath(new URL("../src/wasm/web_installer_wasm.d.ts", import.meta.url));
const CONSTANTS = fileURLToPath(new URL("../src/wasm/contract_constants.ts", import.meta.url));

interface TextSet {
  name: string;
  texts: string[];
}

function readDeclarations(): { file: ts.SourceFile; checker: ts.TypeChecker } {
  const program = ts.createProgram([DECLARATIONS], compilerOptionsOf(SITE_TSCONFIG));
  const file = program.getSourceFile(DECLARATIONS);
  if (file === undefined) throw new Error(`${DECLARATIONS} does not exist. Run wasm-bindgen first.`);
  return { file, checker: program.getTypeChecker() };
}

function textsOf(type: ts.Type): string[] | undefined {
  const members = type.isUnion() ? type.types : [type];
  const texts = members.flatMap((member) => (member.isStringLiteral() ? [member.value] : []));
  return texts.length === members.length ? texts : undefined;
}

function textSetsOf(file: ts.SourceFile, checker: ts.TypeChecker): TextSet[] {
  return file.statements.flatMap((statement) => {
    if (!ts.isTypeAliasDeclaration(statement) || statement.typeParameters !== undefined) return [];
    if (!statement.modifiers?.some((modifier) => modifier.kind === ts.SyntaxKind.ExportKeyword)) return [];
    const texts = textsOf(checker.getTypeAtLocation(statement.name));
    return texts === undefined ? [] : [{ name: statement.name.text, texts }];
  });
}

function memberNameOf(text: string): string {
  return text
    .split("_")
    .map((word) => word.charAt(0).toUpperCase() + word.slice(1))
    .join("");
}

function constantsOf({ name, texts }: TextSet): ts.Statement[] {
  const { factory } = ts;
  const exported = [factory.createModifier(ts.SyntaxKind.ExportKeyword)];
  const members = factory.createObjectLiteralExpression(
    texts.map((text) => factory.createPropertyAssignment(memberNameOf(text), factory.createStringLiteral(text))),
    true,
  );
  const constant = factory.createVariableStatement(
    exported,
    factory.createVariableDeclarationList(
      [
        factory.createVariableDeclaration(
          name,
          undefined,
          undefined,
          factory.createAsExpression(members, factory.createTypeReferenceNode("const")),
        ),
      ],
      ts.NodeFlags.Const,
    ),
  );
  const valueType = factory.createTypeAliasDeclaration(
    exported,
    name,
    undefined,
    factory.createIndexedAccessTypeNode(
      factory.createParenthesizedType(factory.createTypeQueryNode(factory.createIdentifier(name))),
      factory.createTypeOperatorNode(
        ts.SyntaxKind.KeyOfKeyword,
        factory.createTypeQueryNode(factory.createIdentifier(name)),
      ),
    ),
  );
  return [constant, valueType];
}

const { file, checker } = readDeclarations();
const statements = textSetsOf(file, checker).flatMap(constantsOf);
const output = ts.createSourceFile(CONSTANTS, "", ts.ScriptTarget.Latest, false, ts.ScriptKind.TS);
writeFileSync(CONSTANTS, ts.createPrinter().printList(ts.ListFormat.MultiLine, ts.factory.createNodeArray(statements), output));
