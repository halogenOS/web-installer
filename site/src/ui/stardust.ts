// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

// The stardust follows spark() of the swarm vertex shader of the halogenOS boot animation: each spark is born at the
// head of the line, drifts back along it while it rises, turns, shrinks and fades, and is born again.

/** How many sparks a beam has, how far they drift back and how large they are. */
export interface SparkSpec {
  count: number;
  reach: number;
  tile: number;
}

/** Three numbers from 0 to 1 that set when a spark is born, how far it drifts and how high it rises. */
export type SparkSeed = readonly [number, number, number];

export const DustDirection = {
  /** The beam grows to the right, so its sparks drift to the left. */
  Rightward: 1,
  /** The beam grows to the left, so its sparks drift to the right. */
  Leftward: -1,
} as const;
export type DustDirection = (typeof DustDirection)[keyof typeof DustDirection];

/** Where the sparks of one beam live, in CSS pixels of its canvas. */
export interface DustField {
  width: number;
  lineY: number;
  up: number;
  head: number;
  direction: DustDirection;
  share: number;
}

export interface Spark {
  x: number;
  y: number;
  size: number;
  alpha: number;
  turn: number;
}

export interface DustColours {
  core: string;
  halo: string;
}

/** How the sparks of a beam look: the colour of their core, and the soft glow drawn around it. */
export interface DustLook {
  core: string;
  halo: CanvasImageSource;
}

const LIVES_PER_SECOND = 0.9;
const NEAREST_DRIFT = 14;
const FURTHER_DRIFT = 46;
const LOWEST_RISE = 22;
const FURTHER_RISE = 78;
const SWAY = 5;
const PEAK_ALPHA = 0.75;
const SMALLEST_SIZE = 0.6;
const SIZE_BY_RISE = 0.45;
const HALO_ALPHA = 0.45;
/** How far the halo of a spark reaches from its centre, in sizes of the spark. */
const HALO_REACH = 3.4;
/** How the halo fades from its centre to its rim, as offset and opacity: close to a disc of 1.6 sizes blurred with a
 *  deviation of 0.9 sizes, which the halo stands in for without a blur filter on each frame. */
const HALO_FALLOFF: readonly (readonly [number, number])[] = [
  [0, 0.8],
  [0.25, 0.7],
  [0.47, 0.42],
  [0.74, 0.13],
  [1, 0],
];
const FADE_FROM_SHARE = 0.985;

export function seedsOf(count: number, random: () => number): SparkSeed[] {
  return Array.from({ length: count }, () => [random(), random(), random()] as const);
}

/** How much of the dust shows: all of it until the beam is nearly full, then less until none at the end. */
export function dustShownAt(share: number): number {
  return 1 - Math.min(Math.max((share - FADE_FROM_SHARE) / (1 - FADE_FROM_SHARE), 0), 1);
}

/** The spark of `seed` at `time` in seconds, or nothing where it would be off the line. */
export function sparkAt([born, drift, rise]: SparkSeed, time: number, field: DustField, spec: SparkSpec): Spark | undefined {
  const life = (time * LIVES_PER_SECOND + born) % 1;
  const x = field.head - field.direction * life * (NEAREST_DRIFT + FURTHER_DRIFT * drift) * spec.reach;
  if (x < 0 || x > field.width) return undefined;
  const height = Math.max(field.up - 4, 2) / 100;
  const y = field.lineY - life * (LOWEST_RISE + FURTHER_RISE * rise) * height + Math.sin(life * 6 + born * 9) * SWAY * height;
  return {
    x,
    y,
    size: spec.tile * (SMALLEST_SIZE + SIZE_BY_RISE * rise) * (1 - 0.5 * life),
    alpha: (1 - life) ** 2 * PEAK_ALPHA * dustShownAt(field.share),
    turn: drift * Math.PI * 2 + life * 3,
  };
}

/** The radius in CSS pixels of the halo of the largest spark of `spec`. */
function largestHaloOf(spec: SparkSpec): number {
  return spec.tile * (SMALLEST_SIZE + SIZE_BY_RISE) * HALO_REACH;
}

/** Paints the halo of a spark in `colour` onto a new, empty square canvas of `diameter` pixels. */
function paintHalo(context: OffscreenCanvasRenderingContext2D, colour: string, diameter: number): void {
  const radius = diameter / 2;
  const falloff = context.createRadialGradient(radius, radius, 0, radius, radius, radius);
  for (const [offset, opacity] of HALO_FALLOFF) falloff.addColorStop(offset, `rgb(255 255 255 / ${opacity})`);
  context.fillStyle = falloff;
  context.fillRect(0, 0, diameter, diameter);
  context.globalCompositeOperation = "source-in";
  context.fillStyle = colour;
  context.fillRect(0, 0, diameter, diameter);
}

/** The look of the sparks of `spec` in `colours`, with a halo drawn once at the resolution of the screen. */
export function dustLookOf(colours: DustColours, spec: SparkSpec, pixelRatio: number): DustLook | undefined {
  const diameter = Math.ceil(largestHaloOf(spec) * 2 * pixelRatio);
  const halo = new OffscreenCanvas(diameter, diameter);
  const context = halo.getContext("2d");
  if (context === null) return undefined;
  paintHalo(context, colours.halo, diameter);
  return { core: colours.core, halo };
}

export function drawSparks(context: CanvasRenderingContext2D, sparks: readonly Spark[], look: DustLook): void {
  for (const { x, y, size, alpha, turn } of sparks) {
    const halo = size * HALO_REACH;
    context.save();
    context.globalAlpha = alpha * HALO_ALPHA;
    context.drawImage(look.halo, x - halo, y - halo, halo * 2, halo * 2);
    context.translate(x, y);
    context.rotate(turn);
    context.globalAlpha = alpha;
    context.fillStyle = look.core;
    context.beginPath();
    context.moveTo(0, -size);
    context.lineTo(size * 0.87, size * 0.5);
    context.lineTo(-size * 0.87, size * 0.5);
    context.closePath();
    context.fill();
    context.restore();
  }
}
