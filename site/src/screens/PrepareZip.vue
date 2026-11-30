<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import type { SavedZip } from "../install/install_flow.ts";
import { InstallMethod, METHODS } from "../install/install_steps.ts";
import { zipStateOf, type RunReports } from "../install/run_reports.ts";
import { ZipHandoffKind, zipHandoffOf } from "../install/zip_handoff.ts";
import AppIcon from "../ui/AppIcon.vue";
import { buildBarRowsOf } from "../ui/build_bar_rows.ts";
import BuildActions from "../ui/BuildActions.vue";
import { BUTTON_CLASS, ButtonLook, WIDE_BUTTON_CLASS } from "../ui/button_look.ts";
import FailureNotice from "../ui/FailureNotice.vue";
import FileDownloadLink from "../ui/FileDownloadLink.vue";
import FilesToDownload from "../ui/FilesToDownload.vue";
import { Icon } from "../ui/icons.ts";
import ImagesAtWork from "../ui/ImagesAtWork.vue";
import ImagesChecked from "../ui/ImagesChecked.vue";
import { Outcome, OutcomeMarkSize } from "../ui/outcome.ts";
import OutcomeMark from "../ui/OutcomeMark.vue";
import RetryNote from "../ui/RetryNote.vue";
import { SCREEN_TITLE_ID } from "../ui/screen_title.ts";
import ScreenTitle from "../ui/ScreenTitle.vue";
import WaitingNote from "../ui/WaitingNote.vue";
import ZipReadout from "../ui/ZipReadout.vue";
import type { InstallFailure } from "../wasm/contract.ts";

const props = defineProps<{
  build: string;
  fileName: string | undefined;
  reports: RunReports;
  saved: SavedZip | undefined;
  usbProblem: InstallFailure | undefined;
}>();
const emit = defineEmits<{ pick: [files: File[]]; cancel: []; again: []; sideload: [] }>();

const SIDELOAD = METHODS[InstallMethod.Sideload].label;

const handoff = computed(() => (props.saved === undefined ? undefined : zipHandoffOf(props.saved, props.usbProblem)));
const title = computed(() => {
  if (handoff.value === undefined) return "Preparing the zip";
  return handoff.value.kind === ZipHandoffKind.DownloadedForAdb ? "Zip saved" : "Zip ready";
});
const zipSize = computed(() => props.reports.packageWritten?.total);
const erasesForOtherSystems = computed(() => props.reports.plan?.erasesOnWipe === true);
const rows = computed(() => buildBarRowsOf(props.reports));
</script>

<template>
  <section
    :class="saved === undefined
      ? 'rail:grid-cols-[minmax(22rem,5fr)_minmax(0,7fr)]'
      : 'rail:grid-cols-[minmax(22rem,6fr)_minmax(0,7fr)]'"
    class="grid motion-safe:animate-arrive rail:min-h-0 rail:grid-rows-[minmax(0,1fr)]"
    :aria-labelledby="SCREEN_TITLE_ID"
  >
    <div
      class="flex min-w-0 flex-col gap-6 bg-row-alt bg-[radial-gradient(90%_60%_at_30%_62%,var(--stage-glow),transparent_72%)]
             p-(--panel-pad) rail:min-h-0 rail:overflow-y-auto rail:overscroll-contain
             [scrollbar-color:var(--color-border)_transparent]"
    >
      <header class="grid gap-2">
        <div class="flex items-center gap-[0.9rem]">
          <OutcomeMark v-if="saved !== undefined" :outcome="Outcome.Finished" :size="OutcomeMarkSize.Medium" />
          <ScreenTitle class="text-[clamp(1.8rem,1.5rem+1vw,2.3rem)]">{{ title }}</ScreenTitle>
        </div>
        <p class="font-mono text-[0.8125rem] text-on-surface-secondary wrap-anywhere">{{ build }}</p>
      </header>

      <FailureNotice v-if="saved !== undefined && reports.filesKept !== undefined" :failure="reports.filesKept" />
      <ZipReadout :zip="zipStateOf(reports)" :file-name="fileName" :size="saved === undefined ? undefined : zipSize" />

      <FilesToDownload v-if="saved === undefined && reports.fileWait !== undefined" :ask="reports.fileWait" />

      <template v-if="handoff !== undefined">
        <div class="grid gap-[0.35rem]">
          <p v-if="handoff.kind === ZipHandoffKind.OverUsb">
            Restart your phone into the recovery of this release, then send the zip.
          </p>
          <p v-else>
            Restart your phone into the recovery of this release, then send the zip with
            <span class="font-mono text-code whitespace-nowrap">adb sideload</span>.
          </p>
          <p v-if="erasesForOtherSystems">
            If your phone runs another system, format the data in the recovery before you send the zip.
          </p>
        </div>
        <div
          v-if="handoff.kind !== ZipHandoffKind.DownloadedForAdb"
          class="grid grid-cols-[repeat(auto-fit,minmax(13rem,1fr))] gap-[0.7rem]"
        >
          <div v-if="handoff.kind === ZipHandoffKind.OverUsb" class="grid content-start gap-[0.3rem]">
            <button type="button" :class="WIDE_BUTTON_CLASS[ButtonLook.Primary]" @click="emit('sideload')">
              <AppIcon :name="Icon.IntoPhone" />
              {{ SIDELOAD }}
            </button>
            <p class="text-[0.8125rem]/[1.4] text-on-surface-secondary">
              Sends the zip to the recovery over the USB cable.
            </p>
          </div>
          <div class="grid content-start gap-[0.3rem]">
            <FileDownloadLink
              :file="handoff.storedZip"
              :button-class="WIDE_BUTTON_CLASS[handoff.kind === ZipHandoffKind.OverUsb ? ButtonLook.Plain : ButtonLook.Primary]"
            >
              Save the zip
            </FileDownloadLink>
            <p class="text-[0.8125rem]/[1.4] text-on-surface-secondary">
              For <span class="font-mono text-code">adb sideload</span> from a computer.
            </p>
          </div>
        </div>
      </template>

      <footer class="mt-auto flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
        <div
          class="flex min-w-0 flex-[1_1_12rem] items-center gap-[0.6rem] text-sm text-on-surface-secondary
                 [--icon-size:18px]"
        >
          <RetryNote :failed-attempts="reports.failedAttempts" />
        </div>
        <div class="ml-auto flex flex-wrap gap-3">
          <BuildActions
            v-if="saved === undefined"
            :file-wait="reports.fileWait"
            @pick="(files) => emit('pick', files)"
            @cancel="emit('cancel')"
          />
          <button
            v-else
            type="button"
            :class="BUTTON_CLASS[ButtonLook.Plain]"
            @click="emit('again')"
          >
            Back to the releases
          </button>
        </div>
      </footer>
    </div>

    <div
      class="flex min-w-0 flex-col gap-4 p-(--panel-pad) rail:min-h-0 rail:overflow-y-auto rail:overscroll-contain
             [scrollbar-color:var(--color-border)_transparent]"
    >
      <WaitingNote v-if="reports.plan === undefined">
        <span>Reading the release</span>
      </WaitingNote>
      <ImagesAtWork v-else-if="saved === undefined" :plan="reports.plan" :rows="rows" />
      <ImagesChecked v-else :plan="reports.plan" :stock-firmware="rows.stockFirmware" />
    </div>
  </section>
</template>
