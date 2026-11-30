<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import type { InstallPlan } from "../wasm/contract.ts";
import { shortCommit } from "./commits.ts";

defineProps<{ sources: InstallPlan["sources"] }>();
</script>

<template>
  <p
    v-for="source in sources"
    :key="source.repository"
    class="basis-full text-[0.8125rem] text-on-surface-secondary wrap-anywhere"
  >
    Built from <span class="font-mono text-code">{{ source.repository }}</span> at
    <span class="font-mono text-code" :title="source.commit">{{ shortCommit(source.commit) }}</span>
  </p>
</template>
