<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import AppIcon from "./AppIcon.vue";
import { OUTCOME_MARK, OUTCOME_MARK_SIZE_CLASS, type Outcome, type OutcomeMarkSize } from "./outcome.ts";

defineProps<{ outcome: Outcome; size: OutcomeMarkSize }>();
</script>

<template>
  <span
    :class="[OUTCOME_MARK[outcome].colours, OUTCOME_MARK_SIZE_CLASS[size]]"
    class="grid flex-none place-items-center [--icon-stroke:2.25] motion-safe:animate-arrive
           motion-safe:[animation-delay:120ms]"
  >
    <AppIcon :name="OUTCOME_MARK[outcome].icon" />
  </span>
</template>
