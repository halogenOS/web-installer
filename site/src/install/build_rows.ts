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

type ImageRow = Extract<BuildStep, { kind: typeof BuildStepKind.Image }>;

export type RowStep = ImageRow | { kind: LabelledStepKind };

/** A step of the work on one image: the image itself, or one of the inputs of its build. */
type ImageWorkStep = Extract<
  BuildStep,
  { kind: typeof BuildStepKind.Image | typeof BuildStepKind.ImageFiles | typeof BuildStepKind.StockFiles }
>;

function isImageWork(step: BuildStep): step is ImageWorkStep {
  return (
    step.kind === BuildStepKind.Image || step.kind === BuildStepKind.ImageFiles || step.kind === BuildStepKind.StockFiles
  );
}

function hasRow(kind: BuildStepKind): kind is LabelledStepKind {
  return kind in ROW_LABEL;
}

export function rowOfStep(step: BuildStep, readyMadeImages: readonly string[]): RowStep | undefined {
  if (isImageWork(step)) {
    return readyMadeImages.includes(step.partition)
      ? { kind: BuildStepKind.ReadyMadeImages }
      : { kind: BuildStepKind.Image, partition: step.partition };
  }
  return hasRow(step.kind) ? { kind: step.kind } : undefined;
}

export function isRowOfImage(row: RowStep, partition: string): boolean {
  return row.kind === BuildStepKind.Image && row.partition === partition;
}

export function rowLabel(row: RowStep): string {
  return row.kind === BuildStepKind.Image ? row.partition : ROW_LABEL[row.kind];
}
