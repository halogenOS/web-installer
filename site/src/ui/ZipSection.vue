<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import { rowLabel } from "../install/build_rows.ts";
import { ZipProgress, type ZipState } from "../install/run_reports.ts";
import { formatMegabytes, shareOf } from "./amounts.ts";
import { BarEdge } from "./bar_edge.ts";
import { CHECKED_ROW, LABELLED_BAR_LIST_CLASS, RowProgress, WAITING_ROW, type BarRow } from "./bar_row.ts";
import { BarTone } from "./bar_tone.ts";
import BarRowItem from "./BarRowItem.vue";

const props = defineProps<{ fileName: string | undefined; zip: ZipState }>();

const LABEL = "Zip";

function rowOf(zip: ZipState): BarRow {
  switch (zip.kind) {
    case ZipProgress.Saved:
      return CHECKED_ROW;
    case ZipProgress.Waiting:
      return zip.awaited === undefined ? WAITING_ROW : { ...WAITING_ROW, awaitedRow: rowLabel(zip.awaited) };
    case ZipProgress.Writing: {
      const fill = { share: shareOf(zip.written), tone: BarTone.Writing, fillFrom: BarEdge.Start };
      const amount = `${formatMegabytes(zip.written)} written`;
      if (zip.awaited === undefined) return { ...fill, progress: RowProgress.Running, state: amount };
      return { ...fill, progress: RowProgress.Waiting, awaitedRow: rowLabel(zip.awaited), amount };
    }
  }
}

const row = computed(() => rowOf(props.zip));
</script>

<template>
  <section class="grid gap-[0.35rem]" aria-labelledby="zip-file">
    <h2 id="zip-file" class="font-display font-bold">Zip</h2>
    <p v-if="fileName !== undefined" class="font-mono text-[0.8125rem] text-on-surface-secondary wrap-anywhere">
      {{ fileName }}
    </p>
    <ol :class="{ [LABELLED_BAR_LIST_CLASS]: fileName === undefined }" class="mt-[0.6rem] grid gap-[0.15rem]">
      <BarRowItem :row="row" :label="LABEL">
        <template v-if="fileName === undefined" #default>{{ LABEL }}</template>
      </BarRowItem>
    </ol>
  </section>
</template>
