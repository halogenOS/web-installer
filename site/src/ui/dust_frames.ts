// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { onScopeDispose, watch } from "vue";
import { RowProgress } from "./bar_row.ts";

/** What decides whether the stardust of a beam moves. */
export interface DustScene {
  progress: RowProgress;
  motionAllowed: boolean;
  /** Whether the beam shows on screen with a width, as its observers last reported. */
  onScreen: boolean;
}

/** The source of the frames on which the page draws, so that each frame draws once and none draws after a stop. */
export interface FrameClock {
  request(draw: FrameRequestCallback): number;
  cancel(frame: number): void;
}

export const SCREEN_FRAMES: FrameClock = {
  request: (draw) => requestAnimationFrame(draw),
  cancel: (frame) => {
    cancelAnimationFrame(frame);
  },
};

/** The dust moves only while its beam runs and shows, and the person lets the page move things that need not move. */
export function dustMoves({ progress, motionAllowed, onScreen }: DustScene): boolean {
  return progress === RowProgress.Running && motionAllowed && onScreen;
}

/** Draws the dust on each frame while it moves, and stops for good when the scope of the caller ends. */
export function useDustFrames(scene: () => DustScene, drawFrame: (now: number) => void, clock: FrameClock): void {
  let frame: number | undefined;
  const stop = (): void => {
    if (frame !== undefined) clock.cancel(frame);
    frame = undefined;
  };
  const next = (now: number): void => {
    drawFrame(now);
    frame = clock.request(next);
  };
  watch(
    () => dustMoves(scene()),
    (moves) => {
      stop();
      if (moves) frame = clock.request(next);
    },
    { immediate: true, flush: "post" },
  );
  onScopeDispose(stop);
}
