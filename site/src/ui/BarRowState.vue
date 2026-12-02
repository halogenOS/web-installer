<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import AppIcon from "./AppIcon.vue";
import { RowProgress, shownTextOf, type BarRow } from "./bar_row.ts";
import BlockLoader from "./BlockLoader.vue";
import { Icon } from "./icons.ts";

const props = defineProps<{ row: BarRow }>();

const shown = computed(() => shownTextOf(props.row));
const checked = computed(() => props.row.progress === RowProgress.Checked);
</script>

<template>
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
</template>
