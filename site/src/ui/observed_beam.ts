// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { computed, onScopeDispose, ref, watch, type Ref, type ShallowRef } from "vue";

/** The sizes of a beam in CSS pixels, as its observers last reported them. */
export interface BeamBox {
  width: number;
  height: number;
  litWidth: number;
}

export interface ObservedBeam {
  box: Readonly<BeamBox>;
  /** Whether the beam shows on screen with a width. */
  onScreen: Readonly<Ref<boolean>>;
}

/** Follows the size of a beam and of its lit part, and whether the beam shows, so that drawing a frame reads no layout. */
export function useObservedBeam(
  beam: Readonly<ShallowRef<HTMLElement | null>>,
  lit: Readonly<ShallowRef<HTMLElement | null>>,
): ObservedBeam {
  const box: BeamBox = { width: 0, height: 0, litWidth: 0 };
  const wide = ref(false);
  const intersecting = ref(false);
  const beamSizes = new ResizeObserver((entries) => {
    const latest = entries.at(-1);
    if (latest === undefined) return;
    box.width = latest.contentRect.width;
    box.height = latest.contentRect.height;
    wide.value = box.width > 0;
  });
  const litSizes = new ResizeObserver((entries) => {
    const latest = entries.at(-1);
    if (latest !== undefined) box.litWidth = latest.contentRect.width;
  });
  const visibility = new IntersectionObserver((entries) => {
    const latest = entries.at(-1);
    if (latest !== undefined) intersecting.value = latest.isIntersecting;
  });
  const disconnect = (): void => {
    beamSizes.disconnect();
    litSizes.disconnect();
    visibility.disconnect();
  };

  watch(
    [beam, lit],
    ([beamElement, litElement]) => {
      disconnect();
      wide.value = false;
      intersecting.value = false;
      if (beamElement !== null) {
        beamSizes.observe(beamElement);
        visibility.observe(beamElement);
      }
      if (litElement !== null) litSizes.observe(litElement);
    },
    { flush: "post" },
  );
  onScopeDispose(disconnect);

  return { box, onScreen: computed(() => wide.value && intersecting.value) };
}
