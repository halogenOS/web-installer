<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { RowProgress, shownTextOf, type BarRow } from "./bar_row.ts";
import { BeamSize } from "./beam.ts";
import BlockLoader from "./BlockLoader.vue";
import ProgressBeam from "./ProgressBeam.vue";

defineProps<{ bars: readonly BarRow[]; label: string }>();
</script>

<template>
  <li class="grid gap-1 rounded-[10px] px-[0.65rem] pt-[0.85rem] pb-[0.6rem] odd:bg-row-alt row:px-4">
    <span class="min-w-0 text-[0.9375rem] font-semibold wrap-anywhere"><slot /></span>
    <template v-for="(bar, index) in bars" :key="index">
      <span class="grid grid-cols-[minmax(0,1fr)_auto] gap-x-4 text-[0.8125rem]/[1.3]">
        <span class="flex min-w-0 items-center gap-[0.45rem] text-on-surface-secondary">
          <BlockLoader v-if="bar.progress === RowProgress.Waiting" />
          {{ shownTextOf(bar).fullState }}
        </span>
        <span class="text-right tabular-nums">{{ bar.amount }}</span>
      </span>
      <ProgressBeam
        :share="bar.share"
        :tone="bar.tone"
        :fill-from="bar.fillFrom"
        :progress="bar.progress"
        :size="BeamSize.Row"
        :reading="{ label, valueText: shownTextOf(bar).valueText }"
      />
    </template>
  </li>
</template>
