<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import AppIcon from "../ui/AppIcon.vue";
import { BUTTON_CLASS, ButtonLook } from "../ui/button_look.ts";
import FailureNotice from "../ui/FailureNotice.vue";
import { Icon } from "../ui/icons.ts";
import PhoneCheckList from "../ui/PhoneCheckList.vue";
import ScreenFrame from "../ui/ScreenFrame.vue";
import WaitingNote from "../ui/WaitingNote.vue";
import { PhoneMode } from "../wasm/contract_constants.ts";
import type { InstallFailure, PhoneCheck } from "../wasm/contract.ts";

defineProps<{
  build: string;
  checks: readonly PhoneCheck[];
  restarting: PhoneMode | undefined;
  chooserFailure: InstallFailure | undefined;
}>();
const emit = defineEmits<{ chooseAgain: []; phoneNotBack: []; cancel: [] }>();

const NOTHING_WRITTEN_YET = "No images written to your phone";
const RESTART_NOTE: Record<PhoneMode, string> = {
  [PhoneMode.FastbootMode]:
    "The phone restarts into fastboot mode and then into fastbootd, and the page goes on once the phone is back on USB. If the first check does not appear after the phone shows fastbootd, choose the phone again. If the phone does not show fastboot mode or fastbootd, stop waiting for the phone.",
  [PhoneMode.Fastbootd]:
    "The phone restarts into fastbootd for the remaining checks, and the page goes on once the phone is back on USB. If the next check does not appear after the phone shows fastbootd, choose the phone again. If the phone does not show fastbootd, stop waiting for the phone.",
};
const CHOOSE_AGAIN = "Choose the phone again";
const STOP_WAITING = "Stop waiting for the phone";
</script>

<template>
  <ScreenFrame title="Checking the phone" :release="build">
    <FailureNotice v-if="chooserFailure !== undefined" :failure="chooserFailure" />
    <PhoneCheckList v-if="checks.length > 0" :checks="checks" />

    <div v-if="restarting !== undefined" class="grid justify-items-start gap-4 text-pretty">
      <p>{{ RESTART_NOTE[restarting] }}</p>
      <button type="button" :class="BUTTON_CLASS[ButtonLook.Plain]" @click="emit('chooseAgain')">
        <AppIcon :name="Icon.Restart" />
        {{ CHOOSE_AGAIN }}
      </button>
      <button type="button" :class="BUTTON_CLASS[ButtonLook.Quiet]" @click="emit('phoneNotBack')">
        {{ STOP_WAITING }}
      </button>
    </div>

    <template #note>
      <WaitingNote>
        <span>{{ NOTHING_WRITTEN_YET }}</span>
      </WaitingNote>
    </template>

    <template #actions>
      <button type="button" :class="BUTTON_CLASS[ButtonLook.Plain]" @click="emit('cancel')">Cancel</button>
    </template>
  </ScreenFrame>
</template>
