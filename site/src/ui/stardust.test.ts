// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { DustDirection, dustShownAt, seedsOf, sparkAt, type DustField, type SparkSeed } from "./stardust.ts";

const SPEC = { count: 9, reach: 0.6, tile: 2.7 };
const FIELD: DustField = { width: 400, lineY: 8, up: 7, head: 200, direction: DustDirection.Rightward, share: 0.5 };
const SEEDS: SparkSeed[] = [
  [0, 0, 0],
  [0.3, 0.5, 0.2],
  [0.6, 1, 1],
  [0.95, 0.1, 0.7],
];
const TIMES = [0, 0.4, 1.3, 7.9];

function sparksOf(field: DustField): NonNullable<ReturnType<typeof sparkAt>>[] {
  return SEEDS.flatMap((seed) => TIMES.map((time) => sparkAt(seed, time, field, SPEC))).filter((spark) => spark !== undefined);
}

test("the sparks of a beam that grows to the right drift back to the left of its head", () => {
  const sparks = sparksOf(FIELD);
  assert.equal(sparks.length, SEEDS.length * TIMES.length);
  assert.ok(sparks.every(({ x }) => x <= FIELD.head && x >= 0));
});

test("the sparks of a beam that grows to the left drift back to the right of its head", () => {
  const sparks = sparksOf({ ...FIELD, direction: DustDirection.Leftward });
  assert.ok(sparks.every(({ x }) => x >= FIELD.head && x <= FIELD.width));
});

test("no spark shows off the line beside a head at its start", () => {
  assert.ok(sparksOf({ ...FIELD, head: 0 }).every(({ x }) => x === 0));
  assert.equal(sparkAt([0.5, 1, 1], 0, { ...FIELD, head: 0 }, SPEC), undefined);
});

test("the dust shows in full until the beam is nearly full, and fades out once it is full", () => {
  assert.deepEqual([dustShownAt(0), dustShownAt(0.985), dustShownAt(1)], [1, 1, 0]);
  assert.ok(sparksOf({ ...FIELD, share: 1 }).every(({ alpha }) => alpha === 0));
  assert.ok(sparksOf(FIELD).some(({ alpha }) => alpha > 0));
});

test("a spark rises from the line and shrinks as it ages", () => {
  const young = sparkAt([0, 0.5, 0.5], 0.05, FIELD, SPEC);
  const old = sparkAt([0, 0.5, 0.5], 1, FIELD, SPEC);
  assert.ok(young !== undefined && old !== undefined);
  assert.ok(old.y < young.y && old.size < young.size && old.alpha < young.alpha);
});

test("each seed has three numbers from the source of randomness", () => {
  let next = 0;
  const seeds = seedsOf(2, () => (next += 0.1));
  assert.equal(seeds.length, 2);
  assert.deepEqual(seeds.flat().length, 6);
});
