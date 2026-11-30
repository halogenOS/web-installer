<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import { rowLabel } from "../install/build_rows.ts";
import { ZipProgress, type ZipState } from "../install/run_reports.ts";
import { formatMegabytes, formatShare, formatSize, shareOf } from "./amounts.ts";
import { BarEdge } from "./bar_edge.ts";
import { RowProgress } from "./bar_row.ts";
import { BarTone } from "./bar_tone.ts";
import { BeamSize } from "./beam.ts";
import ProgressBeam from "./ProgressBeam.vue";

const props = defineProps<{ zip: ZipState; fileName: string | undefined; size: number | undefined }>();

const LABEL = "Zip";
const CHECKED = "Checked";

interface ZipReading {
  share: number;
  progress: RowProgress;
  figure: string;
  detail: string;
}

function readingOf(zip: ZipState, size: number | undefined): ZipReading {
  switch (zip.kind) {
    case ZipProgress.Saved:
      return { share: 1, progress: RowProgress.Checked, figure: size === undefined ? "" : formatSize(size), detail: CHECKED };
    case ZipProgress.Waiting:
      return {
        share: 0,
        progress: RowProgress.Waiting,
        figure: formatShare(0),
        detail: zip.awaited === undefined ? "Waiting" : `Waiting for ${rowLabel(zip.awaited)}`,
      };
    case ZipProgress.Writing: {
      const written = `${formatMegabytes(zip.written)} written`;
      return {
        share: shareOf(zip.written),
        progress: zip.awaited === undefined ? RowProgress.Running : RowProgress.Waiting,
        figure: formatShare(shareOf(zip.written)),
        detail: zip.awaited === undefined ? written : `${written}, waiting for ${rowLabel(zip.awaited)}`,
      };
    }
  }
}

const reading = computed(() => readingOf(props.zip, props.size));
const settled = computed(() => props.zip.kind === ZipProgress.Saved);
</script>

<template>
  <section class="grid gap-[0.15rem]" :aria-label="LABEL">
    <h2 v-if="!settled" class="font-display font-bold">{{ LABEL }}</h2>
    <p
      :class="settled ? 'text-[clamp(2rem,1.6rem+1.4vw,2.6rem)] font-normal tracking-[-0.02em]'
        : 'text-[clamp(3.25rem,2.6rem+2.6vw,4.75rem)] font-light tracking-[-0.04em]'"
      class="flex flex-wrap items-baseline gap-x-3 leading-none"
      :aria-hidden="settled ? undefined : 'true'"
    >
      <span class="min-w-[3.2ch]">{{ reading.figure }}</span>
      <span v-if="!settled" class="text-[0.9375rem] tracking-normal text-on-surface-secondary">{{ reading.detail }}</span>
    </p>
    <ProgressBeam
      :class="{ '-mt-[0.4rem]': !settled, 'mt-[0.1rem]': settled }"
      :share="reading.share"
      :tone="BarTone.Writing"
      :fill-from="BarEdge.Start"
      :progress="reading.progress"
      :size="settled ? BeamSize.Row : BeamSize.Hero"
      :reading="{ label: LABEL, valueText: reading.detail }"
    />
    <p v-if="fileName !== undefined" class="font-mono text-[0.8125rem] text-on-surface-secondary wrap-anywhere">
      {{ fileName }}
    </p>
  </section>
</template>
