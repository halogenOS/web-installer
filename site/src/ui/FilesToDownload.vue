<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import { ROW_LABEL } from "../install/build_rows.ts";
import { chosenOfAsked, isAskOpen, type FileWait } from "../install/run_reports.ts";
import { AskedFiles, BuildStepKind } from "../wasm/contract_constants.ts";
import { ASK_HEADING_ID } from "./ask_heading.ts";
import DownloadLinkList from "./DownloadLinkList.vue";
import RefusedPickList from "./RefusedPickList.vue";

const props = defineProps<{ ask: FileWait }>();

const GROUP_HEADING: Record<AskedFiles, string> = {
  [AskedFiles.ReleaseFiles]: ROW_LABEL[BuildStepKind.ReleaseFiles],
  [AskedFiles.StockFirmware]: ROW_LABEL[BuildStepKind.StockFirmware],
};

const count = computed(() => chosenOfAsked(props.ask.groups));
const left = computed(() => count.value.total - count.value.chosen);
</script>

<template>
  <section class="grid gap-[1.1rem]" :aria-labelledby="ASK_HEADING_ID">
    <h2 :id="ASK_HEADING_ID" class="font-display font-bold focus:outline-none" tabindex="-1">
      {{ count.total === 1 ? "File to download" : `${count.total} files to download` }}
    </h2>
    <section v-for="group in ask.groups" :key="group.asked" class="grid gap-[0.1rem]">
      <h3 class="text-sm font-semibold text-on-surface-secondary">{{ GROUP_HEADING[group.asked] }}</h3>
      <DownloadLinkList :files="group.files" :checked="ask.checked" />
    </section>
    <RefusedPickList :picks="ask.picks" />
    <p v-if="count.total > 1 && count.chosen === 0" class="text-sm text-on-surface-secondary">
      Choose all {{ count.total }} files at once in the file dialog.
    </p>
    <p v-else-if="count.chosen > 0 && isAskOpen(ask)" class="text-sm text-on-surface-secondary">
      <template v-if="left === 1">
        The page has matched {{ count.chosen }} of {{ count.total }} files. Choose the last one, or wait while the page
        checks it.
      </template>
      <template v-else>
        The page has matched {{ count.chosen }} of {{ count.total }} files. Choose the other {{ left }}, or wait while the
        page checks them.
      </template>
    </p>
  </section>
</template>
