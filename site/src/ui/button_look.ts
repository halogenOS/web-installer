// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
export const ButtonLook = {
  Plain: "plain",
  Primary: "primary",
  Quiet: "quiet",
} as const;
export type ButtonLook = (typeof ButtonLook)[keyof typeof ButtonLook];

const CLASSES_OF_EVERY_LOOK = `inline-flex cursor-pointer items-center gap-[0.6rem] rounded-cell border leading-none
  font-semibold transition-colors duration-150 disabled:cursor-default disabled:opacity-55 has-disabled:cursor-default
  has-disabled:opacity-55 has-focus-visible:focus-ring`;

const REGULAR_SIZE = "min-h-12 justify-center text-[0.9375rem] [--icon-size:18px]";

const FRAMED_PADDING = "px-[1.35rem]";

const COLOURS: Record<ButtonLook, string> = {
  [ButtonLook.Plain]: "border-border text-on-surface hover:bg-hover-on-surface",
  [ButtonLook.Primary]: "border-accent bg-accent text-on-accent hover:border-accent-hover hover:bg-accent-hover",
  [ButtonLook.Quiet]: "border-transparent text-on-surface-secondary hover:text-on-surface",
};

export const BUTTON_CLASS: Record<ButtonLook, string> = {
  [ButtonLook.Plain]: `${CLASSES_OF_EVERY_LOOK} ${REGULAR_SIZE} ${FRAMED_PADDING} ${COLOURS[ButtonLook.Plain]}`,
  [ButtonLook.Primary]: `${CLASSES_OF_EVERY_LOOK} ${REGULAR_SIZE} ${FRAMED_PADDING} ${COLOURS[ButtonLook.Primary]}`,
  [ButtonLook.Quiet]: `${CLASSES_OF_EVERY_LOOK} ${REGULAR_SIZE} px-4 ${COLOURS[ButtonLook.Quiet]}`,
};

const WIDE_SIZE = "min-h-14 w-full justify-start px-[1.6rem] text-base [--icon-size:20px]";

/** A framed button that fills its column, for one of several ways to go on that each have a line of text below. */
export const WIDE_BUTTON_CLASS: Record<typeof ButtonLook.Plain | typeof ButtonLook.Primary, string> = {
  [ButtonLook.Plain]: `${CLASSES_OF_EVERY_LOOK} ${WIDE_SIZE} ${COLOURS[ButtonLook.Plain]}`,
  [ButtonLook.Primary]: `${CLASSES_OF_EVERY_LOOK} ${WIDE_SIZE} ${COLOURS[ButtonLook.Primary]}`,
};
