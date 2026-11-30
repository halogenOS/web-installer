// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { DustDirection } from "./stardust.ts";

export const BarEdge = {
  Start: "start",
  End: "end",
} as const;
export type BarEdge = (typeof BarEdge)[keyof typeof BarEdge];

interface EdgeOfBeam {
  /** Where the lit part starts. A beam filled from the end is drawn mirrored, so its brightest end meets the head. */
  lit: string;
  head: string;
  dust: DustDirection;
}

export const BEAM_EDGE: Record<BarEdge, EdgeOfBeam> = {
  [BarEdge.Start]: { lit: "left-0", head: "left-[calc(var(--share)*100%)]", dust: DustDirection.Rightward },
  [BarEdge.End]: {
    lit: "right-0 -scale-x-100",
    head: "left-[calc((1-var(--share))*100%)]",
    dust: DustDirection.Leftward,
  },
};
