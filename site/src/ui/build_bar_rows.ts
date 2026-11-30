// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { rowLabel } from "../install/build_rows.ts";
import type { Amount, BuildReports, RowWait, StockFirmwareReport } from "../install/run_reports.ts";
import { BlockEdge, Stage } from "../wasm/contract_constants.ts";
import type { BlockDownload } from "../wasm/contract.ts";
import { formatMegabytes, formatMegabytesOfUpTo, formatPercent, shareOf } from "./amounts.ts";
import { BarEdge } from "./bar_edge.ts";
import { CHECKED_ROW, RowProgress, WAITING_ROW, type BarRow } from "./bar_row.ts";
import { BarTone } from "./bar_tone.ts";

const STARTING: BarRow = { ...WAITING_ROW, progress: RowProgress.Running, state: "Starting" };
const FILL_FROM_BLOCK_EDGE: Record<BlockEdge, BarEdge> = {
  [BlockEdge.Start]: BarEdge.Start,
  [BlockEdge.End]: BarEdge.End,
};

export interface BuiltImageRow {
  partition: string;
  row: BarRow;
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

function builtRow({ images }: BuildReports, partition: string): BarRow {
  const report = images[partition];
  if (report === undefined) return WAITING_ROW;
  switch (report.stage) {
    case Stage.UnpackingStockImage:
      return running("Unpacking stock image", BarTone.Writing, report, formatPercent);
    case Stage.ReadingStockFiles:
      return running("Reading stock files", BarTone.Arriving, report, formatMegabytes);
    case Stage.FetchingFiles:
      return running("Downloading files", BarTone.Arriving, report, formatMegabytes);
    case Stage.Building:
      return running("Building", BarTone.Writing, report, formatPercent);
    case Stage.ImageChecked:
      return CHECKED_ROW;
    case Stage.Waiting:
      return waitingRow(report);
  }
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
    built: (reports.plan?.built ?? []).map((partition) => ({ partition, row: builtRow(reports, partition) })),
  };
}
