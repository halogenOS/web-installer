<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import type { Amount } from "../install/run_reports.ts";
import { PickStateKind } from "../wasm/contract_constants.ts";
import type { PickId, ShownPick } from "../wasm/contract.ts";
import { formatPercent, shareOf } from "./amounts.ts";
import { BarEdge } from "./bar_edge.ts";
import { LABELLED_BAR_LIST_CLASS, RowDetail, RowProgress, type BarRow } from "./bar_row.ts";
import { BarTone } from "./bar_tone.ts";
import BarRowItem from "./BarRowItem.vue";

const props = defineProps<{ picks: ShownPick[]; checked: Partial<Record<PickId, Amount>> }>();

const CHECKING: BarRow = {
  share: 0,
  tone: BarTone.Arriving,
  fillFrom: BarEdge.Start,
  state: "Checking",
  progress: RowProgress.Running,
};

function checkingRow(pick: PickId): BarRow {
  const amount = props.checked[pick];
  if (amount === undefined) return CHECKING;
  return { ...CHECKING, share: shareOf(amount), detail: { kind: RowDetail.Amount, amount: formatPercent(amount) } };
}
</script>

<template>
  <ol :class="LABELLED_BAR_LIST_CLASS" class="mt-[0.4rem] grid gap-[0.6rem]" aria-label="Files selected in the file dialog">
    <template v-for="pick in picks" :key="pick.pick">
      <BarRowItem v-if="pick.state.kind === PickStateKind.Checking" :row="checkingRow(pick.pick)" :label="pick.name">
        <span class="font-mono text-code">{{ pick.name }}</span>
      </BarRowItem>
      <li v-else class="grid gap-[0.2rem] row:col-span-full">
        <span class="font-mono text-code wrap-anywhere">{{ pick.name }}</span>
        <div class="grid gap-[0.2rem] text-sm text-error" role="alert">
          <p>{{ pick.state.refusal.cause }}</p>
          <p>{{ pick.state.refusal.nextStep }}</p>
        </div>
      </li>
    </template>
  </ol>
</template>
