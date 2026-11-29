// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { Stage } from "../wasm/contract_constants.ts";
import { InstallMethod, InstallStep, METHODS } from "./install_steps.ts";

const BUILD_STAGES = [Stage.ReleaseRead, Stage.ChoosingFiles, Stage.Building, Stage.Waiting];

test("a stage of the build belongs to the Zip step in the zip run and to the Build step in the flash run", () => {
  for (const stage of BUILD_STAGES) {
    assert.equal(METHODS[InstallMethod.Zip].stepOfStage(stage), InstallStep.Save);
    assert.equal(METHODS[InstallMethod.Flash].stepOfStage(stage), InstallStep.Build);
  }
});

test("a stage of a part that the run never reaches is a broken engine contract that names the stage and the run", () => {
  const unreached = [
    [InstallMethod.Zip, Stage.Installing],
    [InstallMethod.Zip, Stage.Connecting],
    [InstallMethod.Flash, Stage.WritingPackage],
  ] as const;
  for (const [method, stage] of unreached) {
    assert.throws(
      () => METHODS[method].stepOfStage(stage),
      (error) => error instanceof Error && error.message.includes(stage) && error.message.includes(method),
    );
  }
});

test("a sideload builds and writes its zip on the Zip step, then goes on to the phone and install steps", () => {
  const { stepOfStage } = METHODS[InstallMethod.Sideload];
  assert.deepEqual(
    [...BUILD_STAGES, Stage.WritingPackage, Stage.OpeningPhone, Stage.SendingPackage, Stage.PhoneRefused, Stage.SideloadEnded].map(
      stepOfStage,
    ),
    [
      ...BUILD_STAGES.map(() => InstallStep.Save),
      InstallStep.Save,
      InstallStep.Phone,
      InstallStep.Write,
      InstallStep.Phone,
      InstallStep.Done,
    ],
  );
});
