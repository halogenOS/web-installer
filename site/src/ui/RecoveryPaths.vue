<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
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
</template>
