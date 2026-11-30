// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { ChunkOperationKind, JobOutcomeKind, NextStepKind, ReadFault, Stage } from "../wasm/contract_constants.ts";
import { CpuReplyKind, CpuTaskKind, readCpuReply, readCpuTask } from "./cpu_messages.ts";

test("a chunk to compress is read with a kind of chunk operation and its bytes", () => {
  const bytes = new Uint8Array([1, 2, 3]);
  for (const operation of Object.values(ChunkOperationKind)) {
    const task = { kind: CpuTaskKind.Compress, operation, bytes, memoryToHold: 0 };
    assert.deepEqual(readCpuTask(task), task);
  }
});

test("a job is read as the object that the engine hands over", () => {
  const task = { kind: CpuTaskKind.Job, job: { build_image: { partition: "vendor" } }, memoryToHold: 536_870_912 };
  assert.deepEqual(readCpuTask(task), task);
});

test("a task is read only with a known kind and the fields of that kind", () => {
  const tasks = [
    { kind: CpuTaskKind.Compress, operation: "replace_zstd", bytes: new Uint8Array([1]), memoryToHold: 0 },
    { kind: CpuTaskKind.Compress, operation: ChunkOperationKind.ReplaceXz, bytes: [1], memoryToHold: 0 },
    { kind: CpuTaskKind.Compress, operation: ChunkOperationKind.ReplaceXz, bytes: new Uint8Array([1]) },
    { kind: CpuTaskKind.Job, job: "build_image", memoryToHold: 0 },
    { kind: CpuTaskKind.Job, job: { sleep: {} }, memoryToHold: 0 },
    { kind: CpuTaskKind.Job, job: { build_image: "vendor" }, memoryToHold: 0 },
    { kind: CpuTaskKind.Job, job: { build_image: { partition: "vendor" } }, memoryToHold: -1 },
    { kind: CpuTaskKind.Job, memoryToHold: 0 },
    { kind: "sleep" },
    null,
  ];
  for (const task of tasks) assert.equal(readCpuTask(task), undefined);
});

test("a reply of a processor worker is read with the fields of its kind", () => {
  const replies = [
    { kind: CpuReplyKind.Compressed, bytes: new Uint8Array([9]) },
    { kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Done, reply: null }, readBytes: 4096, heldMemory: 65_536 },
    {
      kind: CpuReplyKind.JobDone,
      reply: { kind: JobOutcomeKind.Refused, failure: { cause: "The disk is full.", next_step: { kind: NextStepKind.FreeStorage }, read_fault: ReadFault.Other } },
      readBytes: 0,
      heldMemory: 0,
    },
    { kind: CpuReplyKind.Failed, name: RangeError.name, message: "The chunk is too large." },
    { kind: CpuReplyKind.MemoryRefused },
    { kind: CpuReplyKind.Report, progress: { stage: Stage.Building, partition: "vendor", done: 1, total: 4 } },
  ];
  for (const reply of replies) assert.deepEqual(readCpuReply(reply), reply);
});

test("a reply without the fields of its kind is not read", () => {
  const replies = [
    { kind: CpuReplyKind.Compressed },
    { kind: CpuReplyKind.JobDone, reply: "null" },
    { kind: CpuReplyKind.JobDone, reply: { reply: null } },
    { kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Done } },
    { kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Refused } },
    { kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Done, reply: null } },
    { kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Done, reply: null }, readBytes: 1.5, heldMemory: 0 },
    { kind: CpuReplyKind.JobDone, reply: { kind: JobOutcomeKind.Done, reply: null }, readBytes: 0 },
    { kind: CpuReplyKind.Failed, name: RangeError.name },
    { kind: CpuReplyKind.Report, progress: { stage: Stage.Building, done: 1, total: 4 } },
    { kind: "half_done", bytes: new Uint8Array([9]) },
    "compressed",
  ];
  for (const reply of replies) assert.equal(readCpuReply(reply), undefined);
});
