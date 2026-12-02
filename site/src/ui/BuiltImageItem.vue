<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { shownTextOf } from "./bar_row.ts";
import BarRowState from "./BarRowState.vue";
import { BeamSize } from "./beam.ts";
import type { BuiltImageRow } from "./build_bar_rows.ts";
import ProgressBeam from "./ProgressBeam.vue";

defineProps<{ image: BuiltImageRow }>();
</script>

<template>
  <li
    :style="{ '--bars': image.bars.length }"
    class="grid min-h-9 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-[1.1rem] gap-y-[0.4rem]
           row:col-span-full row:grid-cols-subgrid row:auto-rows-[minmax(2.25rem,auto)] row:gap-y-0"
  >
    <span
      class="col-start-1 row-start-1 overflow-hidden text-sm text-ellipsis whitespace-nowrap
             row:row-end-[calc(var(--bars)_+_1)]"
    >
      <span class="font-mono text-code">{{ image.partition }}</span>
    </span>
    <template v-for="(bar, index) in image.bars" :key="index">
      <ProgressBeam
        :style="{ '--bar': index }"
        class="col-span-full row-start-[calc(var(--bar)_*_2_+_2)] row:col-span-1 row:col-start-2
               row:row-start-[calc(var(--bar)_+_1)]"
        :share="bar.share"
        :tone="bar.tone"
        :fill-from="bar.fillFrom"
        :progress="bar.progress"
        :size="BeamSize.Row"
        :reading="{ label: image.partition, valueText: shownTextOf(bar).valueText }"
      />
      <BarRowState
        :style="{ '--bar': index }"
        class="col-start-2 row-start-[calc(var(--bar)_*_2_+_1)] row:col-start-3 row:row-start-[calc(var(--bar)_+_1)]"
        :row="bar"
      />
    </template>
  </li>
</template>
