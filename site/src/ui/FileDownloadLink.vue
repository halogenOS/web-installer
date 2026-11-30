<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { onBeforeUnmount } from "vue";
import AppIcon from "./AppIcon.vue";
import { Icon } from "./icons.ts";

const props = defineProps<{ file: File; buttonClass: string }>();

const address = URL.createObjectURL(props.file);
onBeforeUnmount(() => {
  URL.revokeObjectURL(address);
});
</script>

<template>
  <a :class="buttonClass" :href="address" :download="file.name">
    <AppIcon :name="Icon.Download" />
    <slot />
  </a>
</template>
