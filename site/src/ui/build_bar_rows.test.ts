// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { RELEASE_BUILD } from "../engine_doubles/contract_fixtures.ts";
import { NO_IMAGE_REPORTS, type BuildReports, type ImageReports } from "../install/run_reports.ts";
import { BlockEdge, BuildStepKind, Stage } from "../wasm/contract_constants.ts";
import type { InstallPlan } from "../wasm/contract.ts";
import { BarEdge } from "./bar_edge.ts";
import { RowProgress, type BarRow } from "./bar_row.ts";
import { BarTone } from "./bar_tone.ts";
import { buildBarRowsOf } from "./build_bar_rows.ts";

const PLAN: InstallPlan = {
  device: "guacamole",
  build: RELEASE_BUILD,
  shipped: ["abl", "boot"],
  built: ["vendor", "odm"],
  withStockFiles: ["vendor"],
  sources: [],
  stockFiles: [],
  install: [],
  erasesOnWipe: false,
};

function reportsOf(reports: Partial<BuildReports>): BuildReports {
  return { plan: PLAN, shipped: undefined, stockFirmware: undefined, images: {}, ...reports };
}

function imageReports(reports: Partial<ImageReports>): ImageReports {
  return { ...NO_IMAGE_REPORTS, ...reports };
}

function barsOf(reports: BuildReports): BarRow[][] {
  return buildBarRowsOf(reports).built.map(({ bars }) => [...bars]);
}

test("each image built by the plan gets a row in the order of the plan, waiting until it reports", () => {
  const { built } = buildBarRowsOf(
    reportsOf({ images: { odm: imageReports({ image: { stage: Stage.Building, partition: "odm", done: 1, total: 4 } }) } }),
  );
  assert.deepEqual(
    built.map(({ partition, bars }) => [partition, bars.map(({ progress }) => progress)]),
    [
      ["vendor", [RowProgress.Waiting, RowProgress.Waiting]],
      ["odm", [RowProgress.Running]],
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
        vendor: imageReports({ stock: { stage: Stage.ReadingStockFiles, partition: "vendor", done: 3, total: 4 } }),
        odm: imageReports({ image: { stage: Stage.Building, partition: "odm", done: 1, total: 2 } }),
      },
    }),
  );
  assert.deepEqual(
    [rows.shipped, rows.built[0]?.bars[1], rows.built[1]?.bars[0]].map((row) => [
      row?.share,
      row?.tone,
      row?.fillFrom,
      row?.progress,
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
      images: { vendor: imageReports({ image: { stage: Stage.ImageChecked, partition: "vendor" } }) },
    }),
  );
  for (const row of [rows.shipped, rows.stockFirmware, rows.built[0]?.bars[0]]) {
    assert.equal(row?.progress, RowProgress.Checked);
    assert.equal(row.share, 1);
  }
  assert.deepEqual(
    rows.built.map(({ checked }) => checked),
    [true, false],
  );
});

test("a checked built image says it is built, where the other checked rows say they are checked", () => {
  const rows = buildBarRowsOf(
    reportsOf({
      shipped: { stage: Stage.FetchedImagesChecked },
      images: { vendor: imageReports({ image: { stage: Stage.ImageChecked, partition: "vendor" } }) },
    }),
  );
  const built = rows.built[0]?.bars[0];
  assert.ok(built?.progress === RowProgress.Checked && rows.shipped.progress === RowProgress.Checked);
  assert.deepEqual([built.state, rows.shipped.state], ["Built", "Checked"]);
});

test("a row that waits for another row names it, and a row that waits for nothing yet is starting", () => {
  const rows = buildBarRowsOf(
    reportsOf({
      shipped: { stage: Stage.Waiting, awaited: { kind: BuildStepKind.StockFirmware } },
      images: {
        vendor: imageReports({ image: { stage: Stage.Waiting, awaited: { kind: BuildStepKind.Image, partition: "odm" } } }),
        odm: imageReports({ files: { stage: Stage.Waiting, awaited: undefined } }),
      },
    }),
  );
  const [vendor, odm] = rows.built.map(({ bars }) => bars);
  assert.ok(rows.shipped.progress === RowProgress.Waiting && vendor?.[0].progress === RowProgress.Waiting);
  assert.deepEqual([vendor.length, vendor[0].awaitedRow], [1, "odm"]);
  assert.notEqual(rows.shipped.awaitedRow, undefined);
  assert.equal(odm?.[0].progress, RowProgress.Running);
});

test("a built image that reads stock files shows the download above the read of the stock files", () => {
  const [vendor, odm] = barsOf(
    reportsOf({
      images: {
        vendor: imageReports({
          files: { stage: Stage.FetchingFiles, partition: "vendor", done: 1, total: 4 },
          stock: { stage: Stage.ReadingStockFiles, partition: "vendor", done: 1, total: 2 },
        }),
        odm: imageReports({ files: { stage: Stage.FetchingFiles, partition: "odm", done: 1, total: 4 } }),
      },
    }),
  );
  assert.deepEqual(
    [vendor?.map(({ share }) => share), odm?.map(({ share }) => share)],
    [[0.25, 0.5], [0.25]],
  );
});

test("the seek in the stock firmware shows the bytes walked so far, on an empty bar", () => {
  const [vendor] = barsOf(
    reportsOf({
      images: { vendor: imageReports({ stock: { stage: Stage.SeekingStockFiles, partition: "vendor", walked: 2_560_000_000 } }) },
    }),
  );
  const seek = vendor?.[1];
  assert.ok(seek?.progress === RowProgress.Running);
  assert.deepEqual([seek.share, seek.amount], [0, "2,560\u00a0MB"]);
  assert.notEqual(seek.state, "Reading stock files");
});

test("an input with every byte is full, still running, until the build starts and the row turns into one bar", () => {
  const finished = imageReports({
    files: { stage: Stage.FetchingFiles, partition: "vendor", done: 4, total: 4 },
    stock: { stage: Stage.ReadingStockFiles, partition: "vendor", done: 2, total: 2 },
    image: { stage: Stage.Waiting, awaited: undefined },
  });
  const [inputs] = barsOf(reportsOf({ images: { vendor: finished } }));
  assert.deepEqual(
    inputs?.map(({ share, progress }) => [share, progress]),
    [
      [1, RowProgress.Running],
      [1, RowProgress.Running],
    ],
  );
  const [building] = barsOf(
    reportsOf({ images: { vendor: { ...finished, image: { stage: Stage.Building, partition: "vendor", done: 1, total: 4 } } } }),
  );
  assert.deepEqual(
    building?.map(({ share, tone }) => [share, tone]),
    [[0.25, BarTone.Writing]],
  );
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
