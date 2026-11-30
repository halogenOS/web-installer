<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
const commit = import.meta.env.DEPLOYED_COMMIT;
</script>

<template>
  <footer v-if="commit !== null" class="font-mono text-xs text-on-bg-secondary select-text">
    <span class="sr-only">Deployed from commit </span>{{ commit }}
  </footer>
</template>
