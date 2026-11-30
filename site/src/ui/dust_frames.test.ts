// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { effectScope, nextTick, ref } from "vue";
import { RowProgress } from "./bar_row.ts";
import { useDustFrames, type FrameClock } from "./dust_frames.ts";

class FakeFrames implements FrameClock {
  readonly #pending = new Map<number, FrameRequestCallback>();
  #last = 0;

  get pending(): number {
    return this.#pending.size;
  }

  request(draw: FrameRequestCallback): number {
    this.#last += 1;
    this.#pending.set(this.#last, draw);
    return this.#last;
  }

  cancel(frame: number): void {
    this.#pending.delete(frame);
  }

  show(now: number): void {
    const due = [...this.#pending.values()];
    this.#pending.clear();
    for (const draw of due) draw(now);
  }
}

async function beamOf(progress: RowProgress) {
  const scene = { progress: ref(progress), motionAllowed: ref(true), onScreen: ref(true) };
  const frames = new FakeFrames();
  const drawn: number[] = [];
  const scope = effectScope();
  scope.run(() => {
    useDustFrames(
      () => ({ progress: scene.progress.value, motionAllowed: scene.motionAllowed.value, onScreen: scene.onScreen.value }),
      (now) => drawn.push(now),
      frames,
    );
  });
  await nextTick();
  return { scene, frames, drawn, scope };
}

test("the dust of a running beam on screen draws once on each frame", async () => {
  const { frames, drawn } = await beamOf(RowProgress.Running);
  frames.show(1);
  frames.show(2);
  assert.deepEqual(drawn, [1, 2]);
  assert.equal(frames.pending, 1);
});

test("the dust stops once the beam is checked", async () => {
  const { scene, frames, drawn } = await beamOf(RowProgress.Running);
  frames.show(1);
  scene.progress.value = RowProgress.Checked;
  await nextTick();
  assert.equal(frames.pending, 0);
  frames.show(2);
  assert.deepEqual(drawn, [1]);
});

test("the dust stops once the person asks for reduced motion, and moves again when they allow it", async () => {
  const { scene, frames, drawn } = await beamOf(RowProgress.Running);
  scene.motionAllowed.value = false;
  await nextTick();
  assert.equal(frames.pending, 0);
  scene.motionAllowed.value = true;
  await nextTick();
  frames.show(1);
  assert.deepEqual(drawn, [1]);
});

test("the dust of a beam off screen asks for no frame until the beam shows", async () => {
  const { scene, frames } = await beamOf(RowProgress.Running);
  scene.onScreen.value = false;
  await nextTick();
  assert.equal(frames.pending, 0);
  scene.onScreen.value = true;
  await nextTick();
  assert.equal(frames.pending, 1);
});

test("the dust stops for good when the beam leaves the page", async () => {
  const { scene, frames, drawn, scope } = await beamOf(RowProgress.Running);
  scope.stop();
  assert.equal(frames.pending, 0);
  scene.onScreen.value = false;
  await nextTick();
  scene.onScreen.value = true;
  await nextTick();
  assert.equal(frames.pending, 0);
  frames.show(1);
  assert.deepEqual(drawn, []);
});

test("a waiting beam asks for no frame", async () => {
  const { frames } = await beamOf(RowProgress.Waiting);
  assert.equal(frames.pending, 0);
});
