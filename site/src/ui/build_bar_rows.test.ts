// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { RELEASE_BUILD } from "../engine_doubles/contract_fixtures.ts";
import type { BuildReports } from "../install/run_reports.ts";
import { BlockEdge, BuildStepKind, Stage } from "../wasm/contract_constants.ts";
import type { InstallPlan } from "../wasm/contract.ts";
import { BarEdge } from "./bar_edge.ts";
import { RowProgress } from "./bar_row.ts";
import { BarTone } from "./bar_tone.ts";
import { buildBarRowsOf } from "./build_bar_rows.ts";

const PLAN: InstallPlan = {
  device: "guacamole",
  build: RELEASE_BUILD,
  shipped: ["abl", "boot"],
  built: ["vendor", "odm"],
  sources: [],
  stockFiles: [],
  install: [],
  erasesOnWipe: false,
};

function reportsOf(reports: Partial<BuildReports>): BuildReports {
  return { plan: PLAN, shipped: undefined, stockFirmware: undefined, images: {}, ...reports };
}

test("each image built by the plan gets a row in the order of the plan, waiting until it reports", () => {
  const { built } = buildBarRowsOf(reportsOf({ images: { odm: { stage: Stage.Building, partition: "odm", done: 1, total: 4 } } }));
  assert.deepEqual(
    built.map(({ partition, row }) => [partition, row.progress]),
    [
      ["vendor", RowProgress.Waiting],
      ["odm", RowProgress.Running],
    ],
  );
});

test("a run without a plan has no built rows, and its ready-made images wait", () => {
  const rows = buildBarRowsOf(reportsOf({ plan: undefined }));
  assert.deepEqual(rows.built, []);
  assert.equal(rows.shipped.progress, RowProgress.Waiting);
  assert.equal(rows.stockFirmware, undefined);
});

test("a running row fills by the share done, in the tone of bytes that arrive or bytes the page writes", () => {
  const rows = buildBarRowsOf(
    reportsOf({
      shipped: { stage: Stage.FetchingImages, done: 1, total: 4 },
      images: {
        vendor: { stage: Stage.FetchingFiles, partition: "vendor", done: 3, total: 4 },
        odm: { stage: Stage.Building, partition: "odm", done: 1, total: 2 },
      },
    }),
  );
  assert.deepEqual(
    [rows.shipped, ...rows.built.map(({ row }) => row)].map(({ share, tone, fillFrom, progress }) => [
      share,
      tone,
      fillFrom,
      progress,
    ]),
    [
      [0.25, BarTone.Arriving, BarEdge.Start, RowProgress.Running],
      [0.75, BarTone.Arriving, BarEdge.Start, RowProgress.Running],
      [0.5, BarTone.Writing, BarEdge.Start, RowProgress.Running],
    ],
  );
});

test("a checked row is full and checked", () => {
  const rows = buildBarRowsOf(
    reportsOf({
      shipped: { stage: Stage.FetchedImagesChecked },
      stockFirmware: { stage: Stage.StockFirmwareChecked },
      images: { vendor: { stage: Stage.ImageChecked, partition: "vendor" } },
    }),
  );
  for (const row of [rows.shipped, rows.stockFirmware, rows.built[0]?.row]) {
    assert.equal(row?.progress, RowProgress.Checked);
    assert.equal(row.share, 1);
  }
});

test("a row that waits for another row names it, and a row that waits for nothing yet is starting", () => {
  const rows = buildBarRowsOf(
    reportsOf({
      shipped: { stage: Stage.Waiting, awaited: { kind: BuildStepKind.StockFirmware } },
      images: {
        vendor: { stage: Stage.Waiting, awaited: { kind: BuildStepKind.Image, partition: "odm" } },
        odm: { stage: Stage.Waiting, awaited: undefined },
      },
    }),
  );
  const [vendor, odm] = rows.built.map(({ row }) => row);
  assert.ok(rows.shipped.progress === RowProgress.Waiting && vendor?.progress === RowProgress.Waiting);
  assert.equal(vendor.awaitedRow, "odm");
  assert.notEqual(rows.shipped.awaitedRow, undefined);
  assert.equal(odm?.progress, RowProgress.Running);
});

test("the stock firmware fills from the edge of the file that its block is read from", () => {
  for (const [readFrom, fillFrom] of [
    [BlockEdge.Start, BarEdge.Start],
    [BlockEdge.End, BarEdge.End],
  ] as const) {
    const fetching = buildBarRowsOf(
      reportsOf({ stockFirmware: { stage: Stage.FetchingStockFirmware, downloaded: 2, block: 8, readFrom } }),
    ).stockFirmware;
    assert.deepEqual([fetching?.share, fetching?.fillFrom, fetching?.progress], [0.25, fillFrom, RowProgress.Running]);
  }
});

test("stock firmware of which only a block is needed is checked with the share of that block", () => {
  const checked = buildBarRowsOf(
    reportsOf({ stockFirmware: { stage: Stage.StockFirmwareBlockChecked, downloaded: 8, block: 8, readFrom: BlockEdge.End } }),
  ).stockFirmware;
  assert.deepEqual([checked?.share, checked?.fillFrom, checked?.progress], [1, BarEdge.End, RowProgress.Checked]);
  assert.notEqual(checked?.amount, undefined);
});
