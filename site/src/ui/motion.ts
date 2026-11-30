// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { onBeforeUnmount, ref, type Ref } from "vue";

const REDUCED_MOTION = "(prefers-reduced-motion: reduce)";

/** Whether the person lets the page move things that do not need to move, following the setting as it changes. */
export function useMotionAllowed(): Readonly<Ref<boolean>> {
  const query = window.matchMedia(REDUCED_MOTION);
  const allowed = ref(!query.matches);
  const follow = (change: MediaQueryListEvent): void => {
    allowed.value = !change.matches;
  };
  query.addEventListener("change", follow);
  onBeforeUnmount(() => {
    query.removeEventListener("change", follow);
  });
  return allowed;
}
