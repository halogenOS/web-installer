<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import { PickStateKind } from "../wasm/contract_constants.ts";
import type { InstallFailure, PickId, ShownPick } from "../wasm/contract.ts";

const props = defineProps<{ picks: ShownPick[] }>();

const refused = computed(() =>
  props.picks.flatMap(({ pick, name, state }): { pick: PickId; name: string; refusal: InstallFailure }[] =>
    state.kind === PickStateKind.Refused ? [{ pick, name, refusal: state.refusal }] : [],
  ),
);
</script>

<template>
  <ol v-if="refused.length > 0" class="mt-[0.4rem] grid gap-[0.6rem]" aria-label="Files selected in the file dialog">
    <li v-for="{ pick, name, refusal } in refused" :key="pick" class="grid gap-[0.2rem]">
      <span class="font-mono text-code wrap-anywhere">{{ name }}</span>
      <div class="grid gap-[0.2rem] text-sm text-error" role="alert">
        <p>{{ refusal.cause }}</p>
        <p>{{ refusal.nextStep }}</p>
      </div>
    </li>
  </ol>
</template>
