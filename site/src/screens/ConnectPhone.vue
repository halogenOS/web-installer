<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed } from "vue";
import type { ConnectScreen } from "../install/install_flow.ts";
import { InstallMethod, METHODS, type PhoneMethod } from "../install/install_steps.ts";
import AppIcon from "../ui/AppIcon.vue";
import { BUTTON_CLASS, ButtonLook } from "../ui/button_look.ts";
import FailureNotice from "../ui/FailureNotice.vue";
import { Icon } from "../ui/icons.ts";
import { Outcome } from "../ui/outcome.ts";
import RecoveryPaths from "../ui/RecoveryPaths.vue";
import RowOutcomeMark from "../ui/RowOutcomeMark.vue";
import ScreenFrame from "../ui/ScreenFrame.vue";
import WaitingNote from "../ui/WaitingNote.vue";
import type { ListedRelease } from "../wasm/contract.ts";

const props = defineProps<{
  release: ListedRelease;
  screen: ConnectScreen;
}>();
const emit = defineEmits<{ connect: []; cancel: [] }>();

interface ConnectTexts {
  needs: readonly { icon: Icon; label: string }[];
  riskLead: string;
  otherSystemNote: string;
  ready: string;
  connecting: string;
}

const CABLE_NEED = { icon: Icon.Cable, label: "USB cable to this computer" } as const;

const TEXTS: Record<PhoneMethod, ConnectTexts> = {
  [InstallMethod.Flash]: {
    needs: [
      { icon: Icon.Unlocked, label: "Bootloader unlocked" },
      { icon: Icon.Power, label: "Phone in fastboot mode" },
      CABLE_NEED,
    ],
    riskLead: "This page writes the images of the release to your phone over the USB cable.",
    otherSystemNote:
      "Coming from another system? You format the data in the recovery after the install. " +
      "Copy your photos and files off the phone first.",
    ready: "Every image built and checked",
    connecting: "Reading the phone",
  },
  [InstallMethod.Sideload]: {
    needs: [
      { icon: Icon.Restart, label: "Recovery for halogenOS zips" },
      { icon: Icon.Power, label: '"Apply update" chosen' },
      CABLE_NEED,
    ],
    riskLead: "This page sends the zip of the release to the recovery on your phone over the USB cable.",
    otherSystemNote:
      `If your phone runs another system, use "${METHODS[InstallMethod.Flash].label}" to install the release ` +
      "with its recovery. Format the data in the recovery after the install.",
    ready: "Zip built and checked",
    connecting: "Reading the phone",
  },
};

const RISK_TITLE = "Your phone may not keep working";
const RISK_REST =
  "Parts of your phone may stop working after the install. " +
  "We disclaim liability for harm from the install to your phone or its data, as far as the law allows.";
const RISK_ACCEPTANCE = "I accept the risk";

const texts = computed(() => TEXTS[props.screen.method]);

const riskAccepted = defineModel<boolean>("riskAccepted", { required: true });
</script>

<template>
  <ScreenFrame title="Connect the phone" :release="release.build">
    <template v-if="screen.refusal !== undefined">
      <FailureNotice :failure="screen.refusal.failure" />
      <RecoveryPaths v-if="screen.refusal.phoneMayShowInstallResult" />
    </template>
    <div
      class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-[0.9rem] rounded-xl border-[1.5px] border-error bg-error/8
             px-[1.15rem] py-4"
      role="note"
      aria-labelledby="risk-title"
    >
      <span class="grid size-7 place-items-center rounded-[7px] bg-error text-surface [--icon-size:17px]">
        <AppIcon :name="Icon.Alert" />
      </span>
      <div class="grid gap-1 leading-[1.45]">
        <p id="risk-title" class="font-display text-[1.0625rem] font-bold text-error">{{ RISK_TITLE }}</p>
        <p>{{ texts.riskLead }} {{ RISK_REST }}</p>
        <label class="mt-2 flex w-fit cursor-pointer items-center gap-3 font-semibold">
          <input
            v-model="riskAccepted"
            :disabled="screen.connecting"
            class="size-5 cursor-pointer accent-error"
            type="checkbox"
          >
          {{ RISK_ACCEPTANCE }}
        </label>
      </div>
    </div>

    <ul class="grid grid-cols-[repeat(auto-fit,minmax(10.5rem,1fr))] gap-3">
      <li
        v-for="need in texts.needs"
        :key="need.label"
        class="grid grid-cols-[auto_minmax(0,1fr)] content-start items-center gap-[0.9rem] rounded-xl border
               border-border bg-surface-raised px-4 py-[0.8rem] leading-[1.35] font-medium"
      >
        <span class="grid size-10 place-items-center rounded-[10px] bg-accent/12 text-accent [--icon-size:22px]">
          <AppIcon :name="need.icon" />
        </span>
        <span>{{ need.label }}</span>
      </li>
    </ul>

    <p class="text-[1.0625rem] font-medium">{{ texts.otherSystemNote }}</p>

    <template #note>
      <WaitingNote v-if="screen.connecting">
        <span>{{ texts.connecting }}</span>
      </WaitingNote>
      <p v-else class="flex items-center gap-[0.6rem]">
        <RowOutcomeMark :outcome="Outcome.Finished" />
        {{ texts.ready }}
      </p>
    </template>

    <template #actions>
      <button
        v-if="screen.connecting"
        type="button"
        :class="BUTTON_CLASS[ButtonLook.Plain]"
        @click="emit('cancel')"
      >
        Cancel
      </button>
      <template v-else>
        <button type="button" :class="BUTTON_CLASS[ButtonLook.Quiet]" @click="emit('cancel')">Back</button>
        <button
          type="button"
          :class="BUTTON_CLASS[ButtonLook.Primary]"
          :disabled="!riskAccepted"
          @click="emit('connect')"
        >
          Connect phone
          <AppIcon :name="Icon.ArrowRight" />
        </button>
      </template>
    </template>
  </ScreenFrame>
</template>
