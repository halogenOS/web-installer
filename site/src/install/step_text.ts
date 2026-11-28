// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { Icon } from "../ui/icons.ts";
import { FlashSlot, PlanStepKind } from "../wasm/contract_constants.ts";
import type { PlanStep } from "../wasm/contract.ts";

const FLASH_TEXT: Record<FlashSlot, (partition: string) => string> = {
  [FlashSlot.Current]: (partition) => `Writing ${partition}`,
  [FlashSlot.Other]: (partition) => `Writing ${partition} to the other slot`,
};

const FLASH_NAME: Record<FlashSlot, (partition: string) => string> = {
  [FlashSlot.Current]: (partition) => partition,
  [FlashSlot.Other]: (partition) => `${partition}, other slot`,
};

export function describeStep(step: PlanStep): string {
  switch (step.step) {
    case PlanStepKind.Flash:
      return FLASH_TEXT[step.slot](step.partition);
    case PlanStepKind.UpdateSuper:
      return "Writing the partition layout";
  }
}

export function nameStep(step: PlanStep): { name: string; icon: Icon | undefined } {
  switch (step.step) {
    case PlanStepKind.Flash:
      return { name: FLASH_NAME[step.slot](step.partition), icon: undefined };
    case PlanStepKind.UpdateSuper:
      return { name: step.super_device, icon: Icon.Layout };
  }
}

export const RESULT_ON_PHONE =
  "The phone screen shows the result of the install once the page has sent the zip and the install has ended.";
