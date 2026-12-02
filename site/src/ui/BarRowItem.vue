<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import { shownTextOf, type BarRow } from "./bar_row.ts";
import BarRowState from "./BarRowState.vue";
import { BeamSize } from "./beam.ts";
import ProgressBeam from "./ProgressBeam.vue";

const props = defineProps<{ row: BarRow; label: string }>();

const shown = computed(() => shownTextOf(props.row));
</script>

<template>
  <li
    :class="$slots.default
      ? 'row:col-span-full row:grid-cols-subgrid'
      : 'row:grid-cols-[minmax(0,1fr)_10.5rem]'"
    class="grid min-h-9 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-[1.1rem] gap-y-[0.4rem] row:gap-y-0"
  >
    <span v-if="$slots.default" class="overflow-hidden text-sm text-ellipsis whitespace-nowrap"><slot /></span>
    <ProgressBeam
      class="col-span-full row-start-2 row:col-auto row:row-auto"
      :share="row.share"
      :tone="row.tone"
      :fill-from="row.fillFrom"
      :progress="row.progress"
      :size="BeamSize.Row"
      :reading="{ label, valueText: shown.valueText }"
    />
    <BarRowState class="col-start-2 row:col-auto" :row="row" />
  </li>
</template>
