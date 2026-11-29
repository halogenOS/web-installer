// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { BuildStepKind } from "../wasm/contract_constants.ts";
import type { BuildStep } from "../wasm/contract.ts";

export const ROW_LABEL = {
  [BuildStepKind.StockFirmware]: "Stock firmware",
  [BuildStepKind.ReleaseFiles]: "Release files",
  [BuildStepKind.ReadyMadeImages]: "Ready-made images",
} as const satisfies Partial<Record<BuildStepKind, string>>;

type LabelledStepKind = keyof typeof ROW_LABEL;

export type RowStep = Extract<BuildStep, { kind: typeof BuildStepKind.Image }> | { kind: LabelledStepKind };

function hasRow(kind: BuildStepKind): kind is LabelledStepKind {
  return kind in ROW_LABEL;
}

export function rowOfStep(step: BuildStep, readyMadeImages: readonly string[]): RowStep | undefined {
  if (step.kind === BuildStepKind.Image) {
    return readyMadeImages.includes(step.partition) ? { kind: BuildStepKind.ReadyMadeImages } : step;
  }
  return hasRow(step.kind) ? { kind: step.kind } : undefined;
}

export function rowLabel(row: RowStep): string {
  return row.kind === BuildStepKind.Image ? row.partition : ROW_LABEL[row.kind];
}
