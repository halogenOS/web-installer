// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
export const BarTone = {
  Arriving: "arriving",
  Writing: "writing",
} as const;
export type BarTone = (typeof BarTone)[keyof typeof BarTone];

/** The lit part and the spark at the head of a beam that moves: pale while bytes arrive, blue while the page writes. */
export const BEAM_TONE_CLASS: Record<BarTone, { lit: string; head: string }> = {
  [BarTone.Arriving]: { lit: "beam-lit-pale", head: "beam-head-pale" },
  [BarTone.Writing]: { lit: "beam-lit-bright", head: "beam-head-bright" },
};
