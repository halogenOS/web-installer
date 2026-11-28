<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import { ROW_LABEL } from "../install/build_rows.ts";
import { chosenOfAsked, type Amount } from "../install/run_reports.ts";
import { AskedFiles, BuildStepKind } from "../wasm/contract_constants.ts";
import type { AskedGroupReport, PickId, ShownPick } from "../wasm/contract.ts";
import AppIcon from "../ui/AppIcon.vue";
import { BUTTON_CLASS, ButtonLook } from "../ui/button_look.ts";
import { Icon } from "../ui/icons.ts";
import ScreenFrame from "../ui/ScreenFrame.vue";
import DownloadLinkList from "../ui/DownloadLinkList.vue";
import PickedFileList from "../ui/PickedFileList.vue";

const props = defineProps<{
  build: string;
  groups: AskedGroupReport[];
  picks: ShownPick[];
  checked: Partial<Record<PickId, Amount>>;
}>();
const emit = defineEmits<{ pick: [files: File[]]; cancel: [] }>();

const GROUP_HEADING: Record<AskedFiles, string> = {
  [AskedFiles.ReleaseFiles]: ROW_LABEL[BuildStepKind.ReleaseFiles],
  [AskedFiles.StockFirmware]: ROW_LABEL[BuildStepKind.StockFirmware],
};

const count = computed(() => chosenOfAsked(props.groups));
const left = computed(() => count.value.total - count.value.chosen);
const pickedOnce = computed(() => count.value.chosen > 0 || props.picks.length > 0);
const endings = computed(() => {
  const names = props.groups.flatMap(({ files }) => files.map(({ file }) => file.file_name));
  return [...new Set(names.map((name) => name.slice(name.lastIndexOf("."))))].join(",");
});

function pick(event: Event): void {
  const input = event.target;
  if (!(input instanceof HTMLInputElement)) return;
  const files = Array.from(input.files ?? []);
  input.value = "";
  if (files.length === 0) return;
  emit("pick", files);
}
</script>

<template>
  <ScreenFrame title="Get the files yourself" :release="build">
    <ol class="grid gap-3">
      <li
        class="grid grid-cols-[auto_minmax(0,1fr)] items-start gap-[1.1rem] rounded-xl border border-border
               bg-surface-raised px-[1.15rem] py-[1.1rem]"
      >
        <span
          class="grid size-7 place-items-center rounded-cell border border-border bg-surface font-display font-bold
                 text-on-surface-secondary"
          aria-hidden="true"
        >
          1
        </span>
        <div class="grid min-w-0 gap-[1.1rem]">
          <h2 class="font-display font-bold">
            {{ count.total === 1 ? "Download the file" : `Download the ${count.total} files` }}
          </h2>
          <section v-for="group in groups" :key="group.asked" class="grid gap-[0.1rem]">
            <h3 class="text-sm font-semibold text-on-surface-secondary">{{ GROUP_HEADING[group.asked] }}</h3>
            <DownloadLinkList :files="group.files" />
          </section>
        </div>
      </li>
      <li
        class="grid grid-cols-[auto_minmax(0,1fr)] items-start gap-[1.1rem] rounded-xl border border-border
               bg-surface-raised px-[1.15rem] py-[1.1rem] row:grid-cols-[auto_minmax(0,1fr)_auto]"
      >
        <span
          class="grid size-7 place-items-center rounded-cell bg-accent font-display font-bold text-on-accent"
          aria-hidden="true"
        >
          2
        </span>
        <div class="grid min-w-0 gap-[0.3rem]">
          <h2 class="font-display font-bold">
            {{ count.total === 1 ? "Choose the downloaded file" : "Choose the downloaded files" }}
          </h2>
          <p v-if="count.total > 1 && pickedOnce" class="text-sm text-on-surface-secondary">
            <template v-if="left === 1">
              The page has matched {{ count.chosen }} of {{ count.total }} files. Choose the last one, or wait if it
              is being checked.
            </template>
            <template v-else>
              The page has matched {{ count.chosen }} of {{ count.total }} files. Choose the other {{ left }}, or wait
              for those being checked.
            </template>
          </p>
          <p v-else-if="count.total > 1" class="text-sm text-on-surface-secondary">
            Select all {{ count.total }} files at once in the file dialog.
          </p>
          <PickedFileList v-if="picks.length > 0" :picks="picks" :checked="checked" />
        </div>
        <label :class="BUTTON_CLASS[ButtonLook.Primary]" class="col-span-full row:col-auto">
          <input
            class="sr-only"
            type="file"
            :accept="endings"
            :multiple="count.total > 1"
            @change="pick"
          >
          {{ count.total === 1 ? "Choose a file" : "Choose files" }}
          <AppIcon :name="Icon.ArrowRight" />
        </label>
      </li>
    </ol>

    <template #actions>
      <button type="button" :class="BUTTON_CLASS[ButtonLook.Plain]" @click="emit('cancel')">Cancel</button>
    </template>
  </ScreenFrame>
</template>
