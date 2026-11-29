<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import type { SavedZip } from "../install/install_flow.ts";
import { zipStateOf, type RunReports } from "../install/run_reports.ts";
import BuildActions from "../ui/BuildActions.vue";
import BuildProgress from "../ui/BuildProgress.vue";
import { BUTTON_CLASS, ButtonLook } from "../ui/button_look.ts";
import FailureNotice from "../ui/FailureNotice.vue";
import FileDownloadLink from "../ui/FileDownloadLink.vue";
import { Outcome } from "../ui/outcome.ts";
import OutcomeMark from "../ui/OutcomeMark.vue";
import RetryNote from "../ui/RetryNote.vue";
import ScreenFrame from "../ui/ScreenFrame.vue";
import ZipSection from "../ui/ZipSection.vue";
import { StepKind } from "../wasm/contract_constants.ts";

const props = defineProps<{
  build: string;
  fileName: string | undefined;
  reports: RunReports;
  saved: SavedZip | undefined;
}>();
const emit = defineEmits<{ pick: [files: File[]]; cancel: []; again: [] }>();

const title = computed(() => {
  if (props.saved === undefined) return "Preparing the zip";
  return props.saved.storedZip === undefined ? "Zip saved" : "Zip ready";
});
const erasesForOtherSystems = computed(
  () => props.reports.plan?.install.some((step) => step.step === StepKind.Erase && step.if_wipe) === true,
);
</script>

<template>
  <ScreenFrame :title="title" :release="build">
    <template v-if="saved !== undefined" #mark>
      <OutcomeMark :outcome="Outcome.Finished" />
    </template>

    <FailureNotice v-if="saved !== undefined && reports.filesKept !== undefined" :failure="reports.filesKept" />
    <ZipSection :file-name="fileName" :zip="zipStateOf(reports)" />
    <template v-if="saved !== undefined">
      <p class="text-[1.0625rem]">
        Restart your phone into the recovery of this release, then send the zip with
        <span class="font-mono text-code whitespace-nowrap">adb sideload</span>.
      </p>
      <p v-if="erasesForOtherSystems" class="text-[1.0625rem]">
        If your phone runs another system, format the data in the recovery before you send the zip.
      </p>
    </template>
    <BuildProgress :reports="reports" />

    <template #note>
      <RetryNote :failed-attempts="reports.failedAttempts" />
    </template>

    <template #actions>
      <BuildActions
        v-if="saved === undefined"
        :file-wait="reports.fileWait"
        @pick="(files) => emit('pick', files)"
        @cancel="emit('cancel')"
      />
      <template v-else>
        <button type="button" :class="BUTTON_CLASS[ButtonLook.Plain]" @click="emit('again')">Back to the releases</button>
        <FileDownloadLink v-if="saved.storedZip !== undefined" :file="saved.storedZip">Save the zip</FileDownloadLink>
      </template>
    </template>
  </ScreenFrame>
</template>
