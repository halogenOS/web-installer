<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { BUTTON_CLASS, ButtonLook } from "../ui/button_look.ts";
import FailureNotice from "../ui/FailureNotice.vue";
import { Outcome, OutcomeMarkSize } from "../ui/outcome.ts";
import OutcomeMark from "../ui/OutcomeMark.vue";
import RecoveryPaths from "../ui/RecoveryPaths.vue";
import ScreenFrame from "../ui/ScreenFrame.vue";
import type { InstallFailure } from "../wasm/contract.ts";

defineProps<{ build: string; filesKept: InstallFailure | undefined }>();
const emit = defineEmits<{ again: [] }>();

const TITLE = "Zip sent";
const LEAD =
  "Look at the phone screen for the result of the install. " +
  "The recovery menu appears after the result, and you choose the next step on the phone.";
</script>

<template>
  <ScreenFrame :title="TITLE" :release="build">
    <template #mark>
      <OutcomeMark :outcome="Outcome.HandedOver" :size="OutcomeMarkSize.Large" />
    </template>

    <FailureNotice v-if="filesKept !== undefined" :failure="filesKept" />
    <p class="text-[1.0625rem]">{{ LEAD }}</p>
    <RecoveryPaths />

    <template #actions>
      <button type="button" :class="BUTTON_CLASS[ButtonLook.Plain]" @click="emit('again')">Back to the releases</button>
    </template>
  </ScreenFrame>
</template>
