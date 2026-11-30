<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import type { InstallEnd } from "../install/run_reports.ts";
import { BUTTON_CLASS, ButtonLook } from "../ui/button_look.ts";
import FailureNotice from "../ui/FailureNotice.vue";
import { Outcome, OutcomeMarkSize } from "../ui/outcome.ts";
import OutcomeMark from "../ui/OutcomeMark.vue";
import PhoneMessages from "../ui/PhoneMessages.vue";
import RecoveryPaths from "../ui/RecoveryPaths.vue";
import ScreenFrame from "../ui/ScreenFrame.vue";

defineProps<{ build: string; end: InstallEnd; phoneMessages: readonly string[] }>();
const emit = defineEmits<{ again: [] }>();
</script>

<template>
  <ScreenFrame title="Installed" :release="build">
    <template #mark>
      <OutcomeMark :outcome="Outcome.Finished" :size="OutcomeMarkSize.Large" />
    </template>

    <FailureNotice v-if="end.filesKept !== undefined" :failure="end.filesKept" />
    <p v-if="end.rebootUnconfirmed === undefined" class="text-[1.0625rem]">
      The phone shows the recovery menu. Move with the volume keys and choose with the power key.
    </p>
    <p v-else class="text-[1.0625rem]">
      Every image is written, but the phone did not confirm the restart into the recovery, because
      {{ end.rebootUnconfirmed }}. Start the recovery with the keys of the phone, then move with the volume keys and
      choose with the power key.
    </p>
    <RecoveryPaths />
    <PhoneMessages :messages="phoneMessages" />

    <template #actions>
      <button type="button" :class="BUTTON_CLASS[ButtonLook.Plain]" @click="emit('again')">
        Install on another phone
      </button>
    </template>
  </ScreenFrame>
</template>
