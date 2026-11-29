// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { RefusalNextStepKind } from "../wasm/contract_constants.ts";
import type { InstallFailure, RefusalFailure, RefusalNextStep } from "../wasm/contract.ts";
import { InstallMethod, METHODS } from "./install_steps.ts";

const USE_ZIP_NEXT_STEP = (way: string): string =>
  `Go back and use "${way}", then install the zip in the recovery of your phone, if that recovery can install it.`;

function textOfNextStep(step: RefusalNextStep): string {
  switch (step.kind) {
    case RefusalNextStepKind.Text:
      return step.text;
    case RefusalNextStepKind.UseZip:
      return USE_ZIP_NEXT_STEP(METHODS[InstallMethod.Zip].label);
  }
}

export function failureOfRefusal({ cause, nextStep }: RefusalFailure): InstallFailure {
  return { cause, nextStep: textOfNextStep(nextStep) };
}
