// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { rowLabel } from "../install/build_rows.ts";
import {
  NO_IMAGE_REPORTS,
  type Amount,
  type BuildReports,
  type ImageFilesReport,
  type ImageReport,
  type ImageReports,
  type RowWait,
  type StockFilesReport,
  type StockFirmwareReport,
} from "../install/run_reports.ts";
import { BlockEdge, Stage } from "../wasm/contract_constants.ts";
import type { BlockDownload } from "../wasm/contract.ts";
import { formatMegabytes, formatMegabytesOfUpTo, formatMegabytesSoFar, formatPercent, shareOf } from "./amounts.ts";
import { BarEdge } from "./bar_edge.ts";
import { CHECKED_ROW, RowProgress, WAITING_ROW, type BarRow } from "./bar_row.ts";
import { BarTone } from "./bar_tone.ts";

const BUILT_ROW: BarRow = { ...CHECKED_ROW, state: "Built" };
const STARTING: BarRow = { ...WAITING_ROW, progress: RowProgress.Running, state: "Starting" };
const FILL_FROM_BLOCK_EDGE: Record<BlockEdge, BarEdge> = {
  [BlockEdge.Start]: BarEdge.Start,
  [BlockEdge.End]: BarEdge.End,
};

/**
 * The row of a built image: one bar for each input of its build until the build starts, then one bar for the image.
 * The row is checked once the image is.
 */
export interface BuiltImageRow {
  partition: string;
  bars: readonly [BarRow, ...BarRow[]];
  checked: boolean;
}

/** The rows that show how far the images of a run are: the ready-made images, the stock firmware and each built one. */
export interface BuildBarRows {
  shipped: BarRow;
  stockFirmware: BarRow | undefined;
  built: BuiltImageRow[];
}

function running(state: string, tone: BarTone, amount: Amount, format: (amount: Amount) => string): BarRow {
  return {
    share: shareOf(amount),
    tone,
    fillFrom: BarEdge.Start,
    state,
    amount: format(amount),
    progress: RowProgress.Running,
  };
}

function waitingRow({ awaited }: RowWait): BarRow {
  return awaited === undefined ? STARTING : { ...WAITING_ROW, awaitedRow: rowLabel(awaited) };
}

function blockAmount({ downloaded, block }: BlockDownload): Amount {
  return { done: downloaded, total: block };
}

function blockFill(report: BlockDownload): Pick<BarRow, "share" | "fillFrom"> {
  return { share: shareOf(blockAmount(report)), fillFrom: FILL_FROM_BLOCK_EDGE[report.readFrom] };
}

function shippedRow({ shipped }: BuildReports): BarRow {
  if (shipped === undefined) return WAITING_ROW;
  switch (shipped.stage) {
    case Stage.FetchingImages:
      return running("Downloading images", BarTone.Arriving, shipped, formatMegabytes);
    case Stage.FetchedImagesChecked:
      return CHECKED_ROW;
    case Stage.Waiting:
      return waitingRow(shipped);
  }
}

function imageBar(report: ImageReport): BarRow {
  switch (report.stage) {
    case Stage.UnpackingStockImage:
      return running("Unpacking stock image", BarTone.Writing, report, formatPercent);
    case Stage.Building:
      return running("Building", BarTone.Writing, report, formatPercent);
    case Stage.ImageChecked:
      return BUILT_ROW;
    case Stage.Waiting:
      return waitingRow(report);
  }
}

/** A bar of an input of a build that has every byte it needs, full, beside the bytes that it took. */
function inputDone(state: string, total: number): BarRow {
  return {
    share: 1,
    tone: BarTone.Arriving,
    fillFrom: BarEdge.Start,
    state,
    amount: formatMegabytesSoFar(total),
    progress: RowProgress.Running,
  };
}

function filesBar(report: ImageFilesReport | undefined): BarRow {
  if (report === undefined) return WAITING_ROW;
  switch (report.stage) {
    case Stage.FetchingFiles:
      return report.done < report.total
        ? running("Downloading files", BarTone.Arriving, report, formatMegabytes)
        : inputDone("Files downloaded", report.total);
    case Stage.Waiting:
      return waitingRow(report);
  }
}

function stockBar(report: StockFilesReport | undefined): BarRow {
  if (report === undefined) return WAITING_ROW;
  switch (report.stage) {
    case Stage.SeekingStockFiles:
      return {
        ...WAITING_ROW,
        state: "Seeking stock files",
        amount: formatMegabytesSoFar(report.walked),
        progress: RowProgress.Running,
      };
    case Stage.ReadingStockFiles:
      return report.done < report.total
        ? running("Reading stock files", BarTone.Arriving, report, formatMegabytes)
        : inputDone("Stock files read", report.total);
    case Stage.Waiting:
      return waitingRow(report);
  }
}

/** Whether the image itself shows the row: once it unpacks, builds, is checked, or waits for another row. */
function showsImage(report: ImageReport | undefined): report is ImageReport {
  return report !== undefined && (report.stage !== Stage.Waiting || report.awaited !== undefined);
}

function builtBars(reports: ImageReports, readsStockFiles: boolean): BuiltImageRow["bars"] {
  if (showsImage(reports.image)) return [imageBar(reports.image)];
  const files = filesBar(reports.files);
  return readsStockFiles ? [files, stockBar(reports.stock)] : [files];
}

function builtRow({ images, plan }: BuildReports, partition: string): BuiltImageRow {
  const reports = images[partition] ?? NO_IMAGE_REPORTS;
  return {
    partition,
    bars: builtBars(reports, plan?.withStockFiles.includes(partition) === true),
    checked: reports.image?.stage === Stage.ImageChecked,
  };
}

function stockFirmwareRow(report: StockFirmwareReport): BarRow {
  switch (report.stage) {
    case Stage.FetchingStockFirmware:
      return {
        ...blockFill(report),
        tone: BarTone.Arriving,
        state: "Downloading",
        amount: formatMegabytesOfUpTo(blockAmount(report)),
        progress: RowProgress.Running,
      };
    case Stage.StockFirmwareChecked:
      return CHECKED_ROW;
    case Stage.StockFirmwareBlockChecked:
      return {
        ...CHECKED_ROW,
        ...blockFill(report),
        amount: `Needed ${formatMegabytes(blockAmount(report))}`,
      };
  }
}

export function buildBarRowsOf(reports: BuildReports): BuildBarRows {
  return {
    shipped: shippedRow(reports),
    stockFirmware: reports.stockFirmware === undefined ? undefined : stockFirmwareRow(reports.stockFirmware),
    built: (reports.plan?.built ?? []).map((partition) => builtRow(reports, partition)),
  };
}
