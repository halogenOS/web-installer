<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import AppIcon from "./AppIcon.vue";
import { RowProgress, shownTextOf, type BarRow } from "./bar_row.ts";
import { BeamSize } from "./beam.ts";
import BlockLoader from "./BlockLoader.vue";
import { Icon } from "./icons.ts";
import ProgressBeam from "./ProgressBeam.vue";

const props = defineProps<{ row: BarRow; label: string }>();

const shown = computed(() => shownTextOf(props.row));
const checked = computed(() => props.row.progress === RowProgress.Checked);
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
    <span
      :class="checked ? 'font-semibold text-accent' : 'text-on-surface-secondary'"
      class="grid justify-items-end text-sm/tight whitespace-nowrap [--icon-size:17px] [--icon-stroke:2.25]"
    >
      <span
        :class="{ 'text-on-surface': shown.details.length > 0 }"
        class="flex items-center gap-[0.35rem]"
      >
        <AppIcon v-if="checked" :name="Icon.Check" />
        <BlockLoader v-else-if="row.progress === RowProgress.Waiting" />
        {{ shown.state }}
      </span>
      <span v-for="(detail, index) in shown.details" :key="index" class="text-[0.8125rem] tabular-nums">{{ detail }}</span>
    </span>
  </li>
</template>
