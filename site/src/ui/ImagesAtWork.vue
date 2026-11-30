<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import { ROW_LABEL } from "../install/build_rows.ts";
import { BuildStepKind } from "../wasm/contract_constants.ts";
import type { InstallPlan } from "../wasm/contract.ts";
import ActivityRow from "./ActivityRow.vue";
import { RowProgress, type BarRow } from "./bar_row.ts";
import type { BuildBarRows } from "./build_bar_rows.ts";
import BuiltFrom from "./BuiltFrom.vue";
import CheckedStrip from "./CheckedStrip.vue";

const props = defineProps<{ plan: InstallPlan; rows: BuildBarRows }>();

const READY_MADE_IMAGES = ROW_LABEL[BuildStepKind.ReadyMadeImages];
const STOCK_FIRMWARE = ROW_LABEL[BuildStepKind.StockFirmware];

function atWork(row: BarRow | undefined): row is BarRow {
  return row !== undefined && row.progress !== RowProgress.Checked;
}

const shippedAtWork = computed(() => props.plan.shipped.length > 0 && atWork(props.rows.shipped));
const builtAtWork = computed(() => props.rows.built.filter(({ row }) => atWork(row)));
const checkedImages = computed(() =>
  props.rows.built.filter(({ row }) => row.progress === RowProgress.Checked).map(({ partition }) => partition),
);
const checkedCount = computed(() => {
  const shipped = props.rows.shipped.progress === RowProgress.Checked ? props.plan.shipped.length : 0;
  return shipped + checkedImages.value.length;
});
const imageCount = computed(() => props.plan.shipped.length + props.plan.built.length);
const everyImageChecked = computed(
  () => !shippedAtWork.value && !atWork(props.rows.stockFirmware) && builtAtWork.value.length === 0,
);
</script>

<template>
  <header class="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
    <h2 class="font-display text-lg font-bold">Images at work</h2>
    <p class="text-sm text-on-surface-secondary">{{ checkedCount }} of {{ imageCount }} checked</p>
    <BuiltFrom :sources="plan.sources" />
  </header>
  <p v-if="everyImageChecked" class="text-sm text-on-surface-secondary">Every image is built and checked.</p>
  <ol v-else class="mb-2 grid content-start gap-[0.35rem]" aria-label="Images at work">
    <ActivityRow v-if="shippedAtWork" :row="rows.shipped" :label="READY_MADE_IMAGES">{{ READY_MADE_IMAGES }}</ActivityRow>
    <ActivityRow
      v-if="atWork(rows.stockFirmware)"
      :row="rows.stockFirmware"
      :label="STOCK_FIRMWARE"
    >
      {{ STOCK_FIRMWARE }}
    </ActivityRow>
    <ActivityRow
      v-for="image in builtAtWork"
      :key="image.partition"
      :row="image.row"
      :label="image.partition"
    >
      <span class="font-mono">{{ image.partition }}</span>
    </ActivityRow>
  </ol>
  <CheckedStrip :plan="plan" :checked-images="checkedImages" :stock-firmware="rows.stockFirmware" />
</template>
