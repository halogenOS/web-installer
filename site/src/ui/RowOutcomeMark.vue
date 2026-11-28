<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import AppIcon from "./AppIcon.vue";
import { OUTCOME_MARK, type Outcome } from "./outcome.ts";

defineProps<{ outcome: Outcome }>();
</script>

<template>
  <span
    :class="OUTCOME_MARK[outcome].colours"
    class="grid size-6 place-items-center rounded-md [--icon-size:15px] [--icon-stroke:2.5]"
  >
    <AppIcon :name="OUTCOME_MARK[outcome].icon" />
  </span>
</template>
