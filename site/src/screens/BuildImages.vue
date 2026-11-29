<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import type { RunReports } from "../install/run_reports.ts";
import BuildActions from "../ui/BuildActions.vue";
import BuildProgress from "../ui/BuildProgress.vue";
import RetryNote from "../ui/RetryNote.vue";
import ScreenFrame from "../ui/ScreenFrame.vue";

defineProps<{ build: string; reports: RunReports }>();
const emit = defineEmits<{ pick: [files: File[]]; cancel: [] }>();
</script>

<template>
  <ScreenFrame title="Building the images" :release="build">
    <BuildProgress :reports="reports" />

    <template #note>
      <RetryNote :failed-attempts="reports.failedAttempts">
        <p>The phone is not needed until every image is built and checked.</p>
      </RetryNote>
    </template>

    <template #actions>
      <BuildActions :file-wait="reports.fileWait" @pick="(files) => emit('pick', files)" @cancel="emit('cancel')" />
    </template>
  </ScreenFrame>
</template>
