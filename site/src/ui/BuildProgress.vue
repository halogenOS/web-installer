<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import type { RunReports } from "../install/run_reports.ts";
import FilesToDownload from "./FilesToDownload.vue";
import ImageSections from "./ImageSections.vue";

defineProps<{ reports: RunReports }>();
</script>

<template>
  <FilesToDownload v-if="reports.fileWait !== undefined" :ask="reports.fileWait" />
  <ImageSections :reports="reports" />
</template>
