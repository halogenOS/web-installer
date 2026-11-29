<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
defineProps<{ failedAttempts: number | undefined }>();
</script>

<template>
  <p v-if="failedAttempts !== undefined" role="status">Retrying a download ({{ failedAttempts }} failed)</p>
  <slot v-else />
</template>
