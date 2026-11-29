<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed, nextTick, useTemplateRef, watch } from "vue";
import { chosenOfAsked, isAskOpen, type FileWait } from "../install/run_reports.ts";
import type { AskedGroupReport } from "../wasm/contract.ts";
import AppIcon from "./AppIcon.vue";
import { ASK_HEADING_ID } from "./ask_heading.ts";
import { BUTTON_CLASS, ButtonLook } from "./button_look.ts";
import { Icon } from "./icons.ts";

const props = defineProps<{ fileWait: FileWait | undefined }>();
const emit = defineEmits<{ pick: [files: File[]]; cancel: [] }>();

const chooser = useTemplateRef<HTMLLabelElement>("chooser");
const openAsk = computed(() => (isAskOpen(props.fileWait) ? props.fileWait : undefined));

function endingsOf(groups: readonly AskedGroupReport[]): string {
  const names = groups.flatMap(({ files }) => files.map(({ file }) => file.file_name));
  return [...new Set(names.map((name) => name.slice(name.lastIndexOf("."))))].join(",");
}

watch(
  openAsk,
  async (ask) => {
    if (ask !== undefined || chooser.value?.contains(document.activeElement) !== true) return;
    await nextTick();
    document.getElementById(ASK_HEADING_ID)?.focus();
  },
  { flush: "pre" },
);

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
  <button type="button" :class="BUTTON_CLASS[ButtonLook.Plain]" @click="emit('cancel')">Cancel</button>
  <label v-if="openAsk !== undefined" ref="chooser" :class="BUTTON_CLASS[ButtonLook.Primary]">
    <input
      class="sr-only"
      type="file"
      :accept="endingsOf(openAsk.groups)"
      :multiple="chosenOfAsked(openAsk.groups).total > 1"
      @change="pick"
    >
    {{ chosenOfAsked(openAsk.groups).total === 1 ? "Choose a file" : "Choose files" }}
    <AppIcon :name="Icon.ArrowRight" />
  </label>
</template>
