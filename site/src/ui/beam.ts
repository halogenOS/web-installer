// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { SparkSpec } from "./stardust.ts";

export const BeamSize = {
  Hero: "hero",
  Mid: "mid",
  Row: "row",
  Thin: "thin",
} as const;
export type BeamSize = (typeof BeamSize)[keyof typeof BeamSize];

/** The sizes of a beam in CSS pixels: the line, the spark at its head, and the room above and below the line. */
export interface BeamMetrics {
  weight: number;
  head: number;
  up: number;
  down: number;
}

export const BEAM_METRICS: Record<BeamSize, BeamMetrics> = {
  [BeamSize.Hero]: { weight: 3, head: 44, up: 44, down: 16 },
  [BeamSize.Mid]: { weight: 2, head: 26, up: 30, down: 10 },
  [BeamSize.Row]: { weight: 2, head: 16, up: 7, down: 7 },
  [BeamSize.Thin]: { weight: 2, head: 12, up: 5, down: 5 },
};

export const BEAM_SPARKS: Record<BeamSize, SparkSpec> = {
  [BeamSize.Hero]: { count: 24, reach: 1, tile: 5 },
  [BeamSize.Mid]: { count: 14, reach: 0.75, tile: 3.6 },
  [BeamSize.Row]: { count: 9, reach: 0.6, tile: 2.7 },
  [BeamSize.Thin]: { count: 7, reach: 0.5, tile: 2.3 },
};

/** What assistive technology reads of a beam: its name, and its value in words. */
export interface BeamReading {
  label: string;
  valueText: string;
}
