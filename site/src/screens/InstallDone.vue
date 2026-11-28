<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import type { InstallEnd } from "../install/run_reports.ts";
import { BUTTON_CLASS, ButtonLook } from "../ui/button_look.ts";
import FailureNotice from "../ui/FailureNotice.vue";
import { Outcome } from "../ui/outcome.ts";
import OutcomeMark from "../ui/OutcomeMark.vue";
import PhoneMessages from "../ui/PhoneMessages.vue";
import ScreenFrame from "../ui/ScreenFrame.vue";

defineProps<{ build: string; end: InstallEnd; phoneMessages: readonly string[] }>();
const emit = defineEmits<{ again: [] }>();

// The items and their order are those of the recovery menu in bootable/recovery: recovery_ui/device.cpp for the
// menus, recovery.cpp for the confirmation of the format.
const RECOVERY_PATHS = [
  {
    title: "Coming from halogenOS",
    choices: ["Reboot system now"],
    result: "Your apps and files stay.",
    erases: false,
  },
  {
    title: "Coming from another system",
    choices: ["Factory reset", "Format data/factory reset", "Format data", "The back arrow at the top", "Reboot system now"],
    result: "This erases every app and file on the phone.",
    erases: true,
  },
] as const;
</script>

<template>
  <ScreenFrame title="Installed" :release="build">
    <template #mark>
      <OutcomeMark :outcome="Outcome.Finished" />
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
    <div class="grid grid-cols-[repeat(auto-fit,minmax(15rem,1fr))] gap-3">
      <section
        v-for="path in RECOVERY_PATHS"
        :key="path.title"
        class="grid content-start gap-2 rounded-xl border border-border bg-surface-raised px-[1.15rem] py-3"
        :aria-label="path.title"
      >
        <h2 class="font-display text-[1.0625rem] font-bold">{{ path.title }}</h2>
        <ol class="grid gap-1">
          <li
            v-for="(choice, index) in path.choices"
            :key="choice"
            class="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-3 font-medium"
          >
            <span class="grid size-6 place-items-center rounded-md bg-accent/12 text-sm text-accent">
              {{ index + 1 }}
            </span>
            {{ choice }}
          </li>
        </ol>
        <p :class="path.erases ? 'font-semibold text-error' : 'text-on-surface-secondary'">{{ path.result }}</p>
      </section>
    </div>
    <PhoneMessages :messages="phoneMessages" />

    <template #actions>
      <button type="button" :class="BUTTON_CLASS[ButtonLook.Plain]" @click="emit('again')">
        Install on another phone
      </button>
    </template>
  </ScreenFrame>
</template>
