<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import type { InstallPlan } from "../wasm/contract.ts";
import AppIcon from "./AppIcon.vue";
import { BarEdge } from "./bar_edge.ts";
import { RowProgress, type BarRow } from "./bar_row.ts";
import { BarTone } from "./bar_tone.ts";
import { BeamSize } from "./beam.ts";
import BuiltFrom from "./BuiltFrom.vue";
import CheckedStrip from "./CheckedStrip.vue";
import { Icon } from "./icons.ts";
import ProgressBeam from "./ProgressBeam.vue";

const props = defineProps<{ plan: InstallPlan; stockFirmware: BarRow | undefined }>();

const CHECKED = "Checked";
const NO_CHECKED_IMAGES: readonly string[] = [];

const imageCount = computed(() => props.plan.shipped.length + props.plan.built.length);
</script>

<template>
  <header class="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
    <h2 class="font-display text-lg font-bold">
      {{ imageCount === 1 ? "1 image checked" : `${imageCount} images checked` }}
    </h2>
    <p v-if="plan.stockFiles.length > 0" class="text-sm text-on-surface-secondary">
      {{ plan.stockFiles.length === 1 ? "From 1 stock file" : `From ${plan.stockFiles.length} stock files` }}
    </p>
    <BuiltFrom :sources="plan.sources" />
  </header>
  <ol
    v-if="plan.built.length > 0"
    class="mb-2 grid grid-cols-[max-content_minmax(4rem,1fr)_max-content] content-start gap-x-[1.1rem]"
    aria-label="Images built here"
  >
    <li
      v-for="partition in plan.built"
      :key="partition"
      class="col-span-full grid min-h-10 grid-cols-subgrid items-center rounded-lg px-[0.6rem] text-sm odd:bg-row-alt
             row:px-[0.9rem]"
    >
      <span class="font-mono text-[0.8125rem]">{{ partition }}</span>
      <ProgressBeam
        :share="1"
        :tone="BarTone.Writing"
        :fill-from="BarEdge.Start"
        :progress="RowProgress.Checked"
        :size="BeamSize.Thin"
        :reading="undefined"
      />
      <span class="inline-flex items-center gap-[0.35rem] justify-self-end font-semibold text-accent [--icon-size:17px] [--icon-stroke:2.25]">
        <AppIcon :name="Icon.Check" />
        {{ CHECKED }}
      </span>
    </li>
  </ol>
  <CheckedStrip :plan="plan" :checked-images="NO_CHECKED_IMAGES" :stock-firmware="stockFirmware" />
</template>
