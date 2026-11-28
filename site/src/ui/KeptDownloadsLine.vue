<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import type { KeptDownloadsState } from "../install/kept_downloads_state.ts";
import AppIcon from "./AppIcon.vue";
import BlockLoader from "./BlockLoader.vue";
import FailureNotice from "./FailureNotice.vue";
import { Icon } from "./icons.ts";
import { LineMark, OFFERS_DELETION, SENTENCE, viewOf } from "./kept_downloads_line_view.ts";

const props = defineProps<{ state: KeptDownloadsState }>();
const emit = defineEmits<{ delete: [] }>();

const view = computed(() => viewOf(props.state));
</script>

<template>
  <FailureNotice v-if="view?.mark === LineMark.Unavailable" :failure="view.failure" />
  <div
    v-else-if="view !== undefined"
    class="flex min-w-0 items-center gap-3"
    :role="view.mark === LineMark.Failed ? 'alert' : 'status'"
  >
    <BlockLoader v-if="view.mark === LineMark.Loader" />
    <AppIcon v-else-if="view.mark === LineMark.Done" class="text-accent" :name="Icon.Check" />
    <AppIcon v-else-if="view.mark === LineMark.Failed" class="text-error" :name="Icon.Alert" />
    <div class="grid min-w-0 gap-1">
      <span>{{ view.sentence }}</span>
      <template v-if="view.mark === LineMark.None || view.mark === LineMark.Failed">
        <span
          v-if="view.error !== undefined"
          class="font-mono text-code text-on-surface-secondary select-text wrap-anywhere"
        >
          {{ view.error.name }}: {{ view.error.message }}
        </span>
      </template>
      <span v-if="view.mark === LineMark.Failed && view.left !== undefined">{{ view.left }}</span>
    </div>
    <button
      v-if="OFFERS_DELETION[view.mark]"
      type="button"
      class="grid size-11 flex-none cursor-pointer place-items-center rounded-cell border border-border text-on-surface
             transition-colors duration-150 hover:bg-hover-on-surface focus-visible:focus-ring"
      :aria-label="SENTENCE.deleteLabel()"
      :title="SENTENCE.deleteLabel()"
      @click="emit('delete')"
    >
      <AppIcon :name="Icon.Erase" />
    </button>
  </div>
</template>
