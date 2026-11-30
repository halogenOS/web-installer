<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed, shallowRef, useTemplateRef, watch } from "vue";
import { BEAM_EDGE, BarEdge } from "./bar_edge.ts";
import { RowProgress } from "./bar_row.ts";
import { BEAM_TONE_CLASS, type BarTone } from "./bar_tone.ts";
import { BEAM_METRICS, BEAM_SPARKS, type BeamReading, type BeamSize } from "./beam.ts";
import { SCREEN_FRAMES, useDustFrames } from "./dust_frames.ts";
import { useMotionAllowed } from "./motion.ts";
import { useObservedBeam } from "./observed_beam.ts";
import { drawSparks, dustLookOf, seedsOf, sparkAt, type DustColours, type Spark } from "./stardust.ts";
import { onThemeChange } from "./theme.ts";

const props = defineProps<{
  share: number;
  tone: BarTone;
  fillFrom: BarEdge;
  progress: RowProgress;
  size: BeamSize;
  /** What assistive technology reads of the beam, or nothing for a beam beside words that already say the same. */
  reading: BeamReading | undefined;
}>();

const MILLISECONDS_PER_SECOND = 1000;

const beam = useTemplateRef<HTMLDivElement>("beam");
const lit = useTemplateRef<HTMLSpanElement>("lit");
const canvas = useTemplateRef<HTMLCanvasElement>("canvas");
const motionAllowed = useMotionAllowed();
const { box, onScreen } = useObservedBeam(beam, lit);

const settled = computed(() => props.progress === RowProgress.Checked);
const sparkling = computed(() => props.progress === RowProgress.Running && motionAllowed.value);
const metrics = computed(() => BEAM_METRICS[props.size]);
const sparkSpec = computed(() => BEAM_SPARKS[props.size]);
const sizeVariables = computed(() => ({
  "--share": props.share,
  "--beam-weight": `${metrics.value.weight}px`,
  "--beam-head": `${metrics.value.head}px`,
  "--beam-up": `${metrics.value.up}px`,
  "--beam-down": `${metrics.value.down}px`,
}));
const litClass = computed(() => (settled.value ? "beam-lit-rest" : BEAM_TONE_CLASS[props.tone].lit));
const announcement = computed(() => {
  const reading = props.reading;
  if (reading === undefined) return { "aria-hidden": "true" } as const;
  return {
    role: "progressbar",
    "aria-label": reading.label,
    "aria-valuemin": 0,
    "aria-valuemax": 100,
    "aria-valuenow": Math.round(props.share * 100),
    "aria-valuetext": reading.valueText,
  } as const;
});

const seeds = computed(() => seedsOf(sparkSpec.value.count, Math.random));
const context = computed(() => canvas.value?.getContext("2d") ?? null);
const dustColours = shallowRef<DustColours | undefined>();
const dustLook = computed(() =>
  dustColours.value === undefined ? undefined : dustLookOf(dustColours.value, sparkSpec.value, window.devicePixelRatio),
);

// The canvas takes the colours of the dust as its text and border colours, which the browser resolves for the theme.
function readDustColours(): void {
  const element = canvas.value;
  if (element === null) return;
  const style = getComputedStyle(element);
  dustColours.value = { core: style.color, halo: style.borderTopColor };
}

watch(canvas, readDustColours, { flush: "post" });
onThemeChange(readDustColours);

function sparksAt(time: number): Spark[] {
  const { width, litWidth } = box;
  const { up, weight } = metrics.value;
  const field = {
    width,
    lineY: up + weight / 2,
    up,
    head: props.fillFrom === BarEdge.Start ? litWidth : width - litWidth,
    direction: BEAM_EDGE[props.fillFrom].dust,
    share: width === 0 ? 0 : litWidth / width,
  };
  return seeds.value.map((seed) => sparkAt(seed, time, field, sparkSpec.value)).filter((spark) => spark !== undefined);
}

function drawFrame(now: number): void {
  const element = canvas.value;
  const look = dustLook.value;
  if (element === null || context.value === null || look === undefined) return;
  const ratio = window.devicePixelRatio;
  const width = Math.round(box.width * ratio);
  const height = Math.round(box.height * ratio);
  if (element.width !== width || element.height !== height) {
    element.width = width;
    element.height = height;
  }
  context.value.setTransform(ratio, 0, 0, ratio, 0, 0);
  context.value.clearRect(0, 0, box.width, box.height);
  drawSparks(context.value, sparksAt(now / MILLISECONDS_PER_SECOND), look);
}

useDustFrames(
  () => ({ progress: props.progress, motionAllowed: motionAllowed.value, onScreen: onScreen.value }),
  drawFrame,
  SCREEN_FRAMES,
);
</script>

<template>
  <div
    ref="beam"
    class="relative h-[calc(var(--beam-up)+var(--beam-weight)+var(--beam-down))] min-w-0"
    v-bind="announcement"
    :style="sizeVariables"
  >
    <span class="pointer-events-none absolute inset-x-0 top-(--beam-up) h-(--beam-weight) rounded-full bg-beam-track" />
    <span
      ref="lit"
      :class="[litClass, BEAM_EDGE[fillFrom].lit]"
      class="pointer-events-none absolute top-(--beam-up) h-(--beam-weight) w-[calc(var(--share)*100%)] overflow-hidden
             rounded-full motion-safe:transition-[width] motion-safe:duration-240 motion-safe:ease-linear"
    >
      <span
        v-if="progress === RowProgress.Running"
        class="absolute inset-0 hidden beam-sweep motion-safe:block motion-safe:animate-beam-sweep"
      />
    </span>
    <span
      v-if="!settled"
      :class="[BEAM_TONE_CLASS[tone].head, BEAM_EDGE[fillFrom].head, { 'opacity-55': progress === RowProgress.Waiting }]"
      class="pointer-events-none absolute top-[calc(var(--beam-up)+var(--beam-weight)/2)] size-(--beam-head)
             -translate-1/2 rounded-full motion-safe:transition-[left] motion-safe:duration-240 motion-safe:ease-linear"
    />
    <canvas
      v-if="sparkling"
      ref="canvas"
      class="pointer-events-none absolute inset-0 size-full border-0 border-beam-dust-halo text-beam-dust-core"
      aria-hidden="true"
    />
  </div>
</template>
