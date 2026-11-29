// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { Icon } from "../ui/icons.ts";
import { PlanStepKind } from "../wasm/contract_constants.ts";
import type { PlanStep } from "../wasm/contract.ts";

export function describeStep(step: PlanStep): string {
  switch (step.step) {
    case PlanStepKind.Flash:
      return `Writing ${step.partition}`;
    case PlanStepKind.UpdateSuper:
      return "Writing the partition layout";
  }
}

export function nameStep(step: PlanStep): { name: string; icon: Icon | undefined } {
  switch (step.step) {
    case PlanStepKind.Flash:
      return { name: step.partition, icon: undefined };
    case PlanStepKind.UpdateSuper:
      return { name: step.super_device, icon: Icon.Layout };
  }
}

export const RESULT_ON_PHONE =
  "The phone screen shows the result of the install once the page has sent the zip and the install has ended.";
