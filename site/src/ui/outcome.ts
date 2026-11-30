// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { Icon } from "./icons.ts";

export const Outcome = { Finished: "finished", HandedOver: "handed_over", Stopped: "stopped" } as const;
export type Outcome = (typeof Outcome)[keyof typeof Outcome];

export const OUTCOME_MARK: Record<Outcome, { icon: Icon; colours: string }> = {
  [Outcome.Finished]: { icon: Icon.Check, colours: "bg-accent text-on-accent" },
  [Outcome.HandedOver]: { icon: Icon.IntoPhone, colours: "bg-accent/12 text-accent" },
  [Outcome.Stopped]: { icon: Icon.Alert, colours: "bg-error/12 text-error" },
};

export const OutcomeMarkSize = {
  /** The mark above the title of a screen. */
  Large: "large",
  /** The mark beside the title of a screen whose title shares its width with another column. */
  Medium: "medium",
} as const;
export type OutcomeMarkSize = (typeof OutcomeMarkSize)[keyof typeof OutcomeMarkSize];

export const OUTCOME_MARK_SIZE_CLASS: Record<OutcomeMarkSize, string> = {
  [OutcomeMarkSize.Large]: "size-14 rounded-[14px] [--icon-size:30px]",
  [OutcomeMarkSize.Medium]: "size-12 rounded-xl [--icon-size:26px]",
};
