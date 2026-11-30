<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed, ref, useId, useTemplateRef, watch, type ShallowRef } from "vue";
import { hostOf } from "../install/release_hosts.ts";
import type { InstallPlan } from "../wasm/contract.ts";
import { formatSize } from "./amounts.ts";
import AppIcon from "./AppIcon.vue";
import { RowProgress, type BarRow } from "./bar_row.ts";
import { Icon } from "./icons.ts";
import { StripPanel } from "./strip_panel.ts";

const props = defineProps<{
  plan: InstallPlan;
  checkedImages: readonly string[];
  stockFirmware: BarRow | undefined;
}>();

const open = ref<StripPanel | undefined>();
const toggles: Record<StripPanel, Readonly<ShallowRef<HTMLButtonElement | null>>> = {
  [StripPanel.ReadyMade]: useTemplateRef("readyMadeToggle"),
  [StripPanel.StockFiles]: useTemplateRef("stockFilesToggle"),
};
const panels: Record<StripPanel, Readonly<ShallowRef<HTMLElement | null>>> = {
  [StripPanel.ReadyMade]: useTemplateRef("readyMadePanel"),
  [StripPanel.StockFiles]: useTemplateRef("stockFilesPanel"),
};
const stripId = useId();
const panelIdOf = (panel: StripPanel): string => `${stripId}-${panel}`;
const headingIdOf = (panel: StripPanel): string => `${panelIdOf(panel)}-heading`;

const neededOfStock = computed(() =>
  props.stockFirmware?.progress === RowProgress.Checked ? props.stockFirmware.amount : undefined,
);

const TOGGLE_CLASS = `inline-flex min-h-9 cursor-pointer items-center gap-[0.3rem] rounded-lg border border-border
  pr-[0.45rem] pl-3 text-[0.8125rem] font-medium transition-colors duration-150 [--icon-size:15px] [--icon-stroke:2]
  hover:bg-hover-on-surface [&_svg]:transition-transform [&_svg]:duration-150 aria-expanded:[&_svg]:rotate-180`;

function toggle(panel: StripPanel): void {
  open.value = open.value === panel ? undefined : panel;
}

watch(
  open,
  (panel) => {
    if (panel !== undefined) panels[panel].value?.scrollIntoView({ block: "nearest" });
  },
  { flush: "post" },
);

function closeWithEscape(event: KeyboardEvent): void {
  const panel = open.value;
  if (event.key !== "Escape" || panel === undefined) return;
  open.value = undefined;
  toggles[panel].value?.focus();
}
</script>

<template>
  <div
    class="flex flex-wrap items-center gap-x-[0.6rem] gap-y-2 border-t border-border pt-4"
    @keydown="closeWithEscape"
  >
    <template v-if="checkedImages.length > 0">
      <span class="mr-1 text-sm font-semibold">Checked</span>
      <span
        v-for="image in checkedImages"
        :key="image"
        class="inline-flex min-h-9 items-center gap-[0.35rem] rounded-lg bg-row-alt px-[0.7rem] font-mono text-[0.8125rem]
               [--icon-size:15px] [--icon-stroke:2.25]"
      >
        <AppIcon class="text-accent" :name="Icon.Check" />
        {{ image }}
        <span class="sr-only">, checked</span>
      </span>
    </template>
    <button
      v-if="plan.shipped.length > 0"
      ref="readyMadeToggle"
      type="button"
      :class="TOGGLE_CLASS"
      :aria-expanded="open === StripPanel.ReadyMade"
      :aria-controls="panelIdOf(StripPanel.ReadyMade)"
      @click="toggle(StripPanel.ReadyMade)"
    >
      {{ plan.shipped.length }} ready-made
      <span class="sr-only">images</span>
      <AppIcon :name="Icon.ChevronDown" />
    </button>
    <button
      v-if="plan.stockFiles.length > 0"
      ref="stockFilesToggle"
      type="button"
      :class="TOGGLE_CLASS"
      :aria-expanded="open === StripPanel.StockFiles"
      :aria-controls="panelIdOf(StripPanel.StockFiles)"
      @click="toggle(StripPanel.StockFiles)"
    >
      {{ plan.stockFiles.length === 1 ? "1 stock file" : `${plan.stockFiles.length} stock files` }}
      <AppIcon :name="Icon.ChevronDown" />
    </button>
    <section
      :id="panelIdOf(StripPanel.ReadyMade)"
      ref="readyMadePanel"
      class="basis-full rounded-xl border border-border bg-surface-raised px-4 py-[0.9rem]"
      :hidden="open !== StripPanel.ReadyMade"
      :aria-labelledby="headingIdOf(StripPanel.ReadyMade)"
    >
      <h3 :id="headingIdOf(StripPanel.ReadyMade)" class="mb-[0.4rem] text-sm font-semibold">
        {{ plan.shipped.length === 1 ? "1 ready-made image" : `${plan.shipped.length} ready-made images` }}
      </h3>
      <p class="font-mono text-[0.8125rem]/[1.6] text-on-surface-secondary wrap-anywhere">
        {{ plan.shipped.join(" · ") }}
      </p>
    </section>
    <section
      :id="panelIdOf(StripPanel.StockFiles)"
      ref="stockFilesPanel"
      class="basis-full rounded-xl border border-border bg-surface-raised px-4 py-[0.9rem]"
      :hidden="open !== StripPanel.StockFiles"
      :aria-labelledby="headingIdOf(StripPanel.StockFiles)"
    >
      <h3 :id="headingIdOf(StripPanel.StockFiles)" class="mb-[0.4rem] text-sm font-semibold">
        Stock firmware
      </h3>
      <p v-if="neededOfStock !== undefined" class="mb-[0.35rem] text-[0.8125rem] text-on-surface-secondary">
        {{ neededOfStock }}
      </p>
      <ol class="grid gap-[0.1rem]">
        <li
          v-for="file in plan.stockFiles"
          :key="file.address"
          class="grid min-h-[1.9rem] grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 text-[0.8125rem]
                 max-row:grid-cols-1 max-row:py-[0.3rem]"
        >
          <span class="font-mono text-code wrap-anywhere">{{ file.file_name }}</span>
          <span class="whitespace-nowrap text-on-surface-secondary">
            {{ formatSize(file.size) }} · {{ hostOf(file.address) }}
          </span>
        </li>
      </ol>
    </section>
  </div>
</template>
