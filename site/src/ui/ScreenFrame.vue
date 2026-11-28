<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
defineProps<{ title: string; release?: string | undefined }>();
</script>

<template>
  <section
    class="grid motion-safe:animate-arrive rail:min-h-0 rail:grid-rows-[minmax(0,1fr)_auto]"
    aria-labelledby="screen-title"
  >
    <div
      class="rail:-mx-(--panel-pad) rail:-mt-(--panel-pad) rail:min-h-0 rail:overflow-y-auto rail:overscroll-contain
             rail:scroll-shadows rail:[scrollbar-gutter:stable]
             [scrollbar-color:var(--color-border)_transparent]"
    >
      <div class="grid content-start gap-8 pb-8 rail:px-(--panel-pad) rail:pt-(--panel-pad)">
        <header class="grid gap-[0.6rem]">
          <slot name="mark" />
          <h1
            id="screen-title"
            class="font-display text-[clamp(1.9rem,1.5rem+1.2vw,2.45rem)] leading-[1.1] font-semibold tracking-tight
                   text-balance focus:outline-none"
            tabindex="-1"
          >
            {{ title }}
          </h1>
          <p v-if="release" class="font-mono text-code text-on-surface-secondary wrap-anywhere">{{ release }}</p>
        </header>
        <div class="grid gap-7">
          <slot />
        </div>
      </div>
    </div>
    <!-- The footer clips nothing; its overflow only lets it keep the gutter of the body's scrollbar, so the actions
         end at the right edge of the body content. -->
    <footer
      v-if="$slots.note || $slots.actions"
      class="rail:-mx-(--panel-pad) rail:-mb-(--panel-pad) rail:overflow-hidden rail:px-(--panel-pad)
             rail:pb-(--panel-pad) rail:[scrollbar-gutter:stable]"
    >
      <div class="flex flex-wrap items-center justify-between gap-x-6 gap-y-4 border-t border-border pt-6">
        <div
          class="flex min-w-0 flex-[1_1_16rem] items-center gap-[0.6rem] text-sm text-on-surface-secondary
                 [--icon-size:18px]"
        >
          <slot name="note" />
        </div>
        <div class="ml-auto flex flex-wrap gap-3">
          <slot name="actions" />
        </div>
      </div>
    </footer>
  </section>
</template>
