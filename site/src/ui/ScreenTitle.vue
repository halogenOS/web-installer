<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { SCREEN_TITLE_ID } from "./screen_title.ts";
</script>

<template>
  <h1
    :id="SCREEN_TITLE_ID"
    class="font-display leading-[1.1] font-semibold tracking-tight text-balance focus:outline-none"
    tabindex="-1"
  >
    <slot />
  </h1>
</template>
