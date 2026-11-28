<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import type { Amount } from "../install/run_reports.ts";
import { RESULT_ON_PHONE } from "../install/step_text.ts";
import AppIcon from "../ui/AppIcon.vue";
import { formatMegabytes, shareOf } from "../ui/amounts.ts";
import { BarEdge } from "../ui/bar_edge.ts";
import { LABELLED_BAR_LIST_CLASS, RowProgress, type BarRow } from "../ui/bar_row.ts";
import { BarTone } from "../ui/bar_tone.ts";
import BarRowItem from "../ui/BarRowItem.vue";
import { Icon } from "../ui/icons.ts";
import ScreenFrame from "../ui/ScreenFrame.vue";

const props = defineProps<{ build: string; sent: Amount }>();

const TITLE = "Sending to the phone";
const LABEL = "Zip";

const everyPartSent = computed(() => props.sent.done === props.sent.total);

const row = computed(
  (): BarRow => ({
    share: shareOf(props.sent),
    tone: BarTone.Writing,
    fillFrom: BarEdge.Start,
    state: formatMegabytes(props.sent),
    progress: everyPartSent.value ? RowProgress.Checked : RowProgress.Running,
  }),
);
</script>

<template>
  <ScreenFrame :title="TITLE" :release="build">
    <ol :class="LABELLED_BAR_LIST_CLASS" class="grid gap-[0.15rem]">
      <BarRowItem :row="row" :label="LABEL">{{ LABEL }}</BarRowItem>
    </ol>

    <p v-if="everyPartSent" class="text-[1.0625rem]">{{ RESULT_ON_PHONE }}</p>

    <template #note>
      <AppIcon :name="Icon.Cable" />
      <p>Keep the phone plugged in and this page open.</p>
    </template>
  </ScreenFrame>
</template>
