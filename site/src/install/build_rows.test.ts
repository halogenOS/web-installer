// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { BuildStepKind } from "../wasm/contract_constants.ts";
import { rowLabel, rowOfStep } from "./build_rows.ts";

test("the download and the stock files of a built image belong to the row of that image", () => {
  for (const kind of [BuildStepKind.Image, BuildStepKind.ImageFiles, BuildStepKind.StockFiles]) {
    assert.deepEqual(rowOfStep({ kind, partition: "vendor" }, ["boot"]), { kind: BuildStepKind.Image, partition: "vendor" });
  }
});

test("a step of a ready-made image belongs to the row of the ready-made images", () => {
  assert.deepEqual(rowOfStep({ kind: BuildStepKind.ImageFiles, partition: "boot" }, ["boot"]), {
    kind: BuildStepKind.ReadyMadeImages,
  });
});

test("the zip has no row, and a row with a label is named by it", () => {
  assert.equal(rowOfStep({ kind: BuildStepKind.Zip }, []), undefined);
  const stockFirmware = rowOfStep({ kind: BuildStepKind.StockFirmware }, []);
  assert.ok(stockFirmware !== undefined);
  assert.notEqual(rowLabel(stockFirmware), BuildStepKind.StockFirmware);
});
