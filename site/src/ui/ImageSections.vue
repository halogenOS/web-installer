<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import { ROW_LABEL, rowLabel } from "../install/build_rows.ts";
import type { Amount, BuildReports, RowWait, StockFirmwareReport } from "../install/run_reports.ts";
import { BlockEdge, BuildStepKind, Stage } from "../wasm/contract_constants.ts";
import type { BlockDownload } from "../wasm/contract.ts";
import { formatMegabytes, formatPercent, megabytesOf, shareOf } from "./amounts.ts";
import { BarEdge } from "./bar_edge.ts";
import { CHECKED_ROW, LABELLED_BAR_LIST_CLASS, RowProgress, WAITING_ROW, type BarRow } from "./bar_row.ts";
import { BarTone } from "./bar_tone.ts";
import BarRowItem from "./BarRowItem.vue";
import WaitingNote from "./WaitingNote.vue";

const props = defineProps<{ reports: BuildReports }>();

const STARTING: BarRow = { ...WAITING_ROW, progress: RowProgress.Running, state: "Starting" };
const READY_MADE_IMAGES = ROW_LABEL[BuildStepKind.ReadyMadeImages];
const STOCK_FIRMWARE = ROW_LABEL[BuildStepKind.StockFirmware];
const FILL_FROM_BLOCK_EDGE: Record<BlockEdge, BarEdge> = {
  [BlockEdge.Start]: BarEdge.Start,
  [BlockEdge.End]: BarEdge.End,
};
const GIT_SHORT_COMMIT_LENGTH = 7;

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

function shippedRow(): BarRow {
  const { shipped } = props.reports;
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

function builtRow(partition: string): BarRow {
  const report = props.reports.images[partition];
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
    case Stage.FetchingStockFirmware: {
      const megabytes = megabytesOf(blockAmount(report));
      return {
        ...blockFill(report),
        tone: BarTone.Arriving,
        state: "Downloading",
        amount: `${megabytes.done} MB of up to ${megabytes.total} MB`,
        progress: RowProgress.Running,
      };
    }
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

const shippedImages = computed(shippedRow);
const stockFirmwareImages = computed(() => {
  const { stockFirmware } = props.reports;
  return stockFirmware === undefined ? undefined : stockFirmwareRow(stockFirmware);
});
const builtImages = computed(() =>
  (props.reports.plan?.built ?? []).map((partition) => ({ partition, row: builtRow(partition) })),
);

function shortCommit(commit: string): string {
  return commit.slice(0, GIT_SHORT_COMMIT_LENGTH);
}
</script>

<template>
  <WaitingNote v-if="reports.plan === undefined">
    <span>Reading the release</span>
  </WaitingNote>
  <template v-else>
    <section class="grid gap-[0.35rem]" aria-labelledby="images-shipped">
      <h2 id="images-shipped" class="font-display font-bold">{{ READY_MADE_IMAGES }}</h2>
      <p class="font-mono text-[0.8125rem] text-on-surface-secondary wrap-anywhere">{{ reports.plan.shipped.join(" · ") }}</p>
      <ol class="mt-[0.6rem] grid gap-[0.15rem]">
        <BarRowItem :row="shippedImages" :label="READY_MADE_IMAGES" />
      </ol>
    </section>

    <section class="grid gap-[0.35rem]" aria-labelledby="images-built">
      <h2 id="images-built" class="font-display font-bold">Built here</h2>
      <p
        v-for="source in reports.plan.sources"
        :key="source.repository"
        class="text-sm text-on-surface-secondary wrap-anywhere"
      >
        From <span class="font-mono text-code">{{ source.repository }}</span> at
        <span class="font-mono text-code" :title="source.commit">{{ shortCommit(source.commit) }}</span>
      </p>
      <p v-if="reports.plan.stockFiles.length > 0" class="text-sm text-on-surface-secondary wrap-anywhere">
        From the stock firmware
        <span class="font-mono text-code">{{ reports.plan.stockFiles.map((file) => file.file_name).join(" · ") }}</span>
      </p>
      <ol :class="LABELLED_BAR_LIST_CLASS" class="mt-[0.6rem] grid gap-[0.15rem]">
        <BarRowItem
          v-if="stockFirmwareImages !== undefined"
          :row="stockFirmwareImages"
          :label="STOCK_FIRMWARE"
        >
          {{ STOCK_FIRMWARE }}
        </BarRowItem>
        <BarRowItem
          v-for="image in builtImages"
          :key="image.partition"
          :row="image.row"
          :label="image.partition"
        >
          <span class="font-mono text-code">{{ image.partition }}</span>
        </BarRowItem>
      </ol>
    </section>
  </template>
</template>
