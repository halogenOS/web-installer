<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import { ROW_LABEL } from "../install/build_rows.ts";
import type { BuildReports } from "../install/run_reports.ts";
import { BuildStepKind } from "../wasm/contract_constants.ts";
import { LABELLED_BAR_LIST_CLASS } from "./bar_row.ts";
import BarRowItem from "./BarRowItem.vue";
import { buildBarRowsOf } from "./build_bar_rows.ts";
import { shortCommit } from "./commits.ts";
import WaitingNote from "./WaitingNote.vue";

const props = defineProps<{ reports: BuildReports }>();

const READY_MADE_IMAGES = ROW_LABEL[BuildStepKind.ReadyMadeImages];
const STOCK_FIRMWARE = ROW_LABEL[BuildStepKind.StockFirmware];

const rows = computed(() => buildBarRowsOf(props.reports));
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
        <BarRowItem :row="rows.shipped" :label="READY_MADE_IMAGES" />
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
          v-if="rows.stockFirmware !== undefined"
          :row="rows.stockFirmware"
          :label="STOCK_FIRMWARE"
        >
          {{ STOCK_FIRMWARE }}
        </BarRowItem>
        <BarRowItem
          v-for="image in rows.built"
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
