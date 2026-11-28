// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { FlashSlot, PlanStepKind } from "../wasm/contract_constants.ts";
import type { PlanStep } from "../wasm/contract.ts";
import { describeStep, nameStep } from "./step_text.ts";

function flash(slot: FlashSlot): PlanStep {
  return { step: PlanStepKind.Flash, partition: "modem", logical: false, slot };
}

test("a flash to the current slot names the partition alone", () => {
  assert.equal(describeStep(flash(FlashSlot.Current)), "Writing modem");
  assert.equal(nameStep(flash(FlashSlot.Current)).name, "modem");
});

test("a flash to the other slot is a row of its own that names the other slot", () => {
  assert.equal(describeStep(flash(FlashSlot.Other)), "Writing modem to the other slot");
  assert.equal(nameStep(flash(FlashSlot.Other)).name, "modem, other slot");
});
