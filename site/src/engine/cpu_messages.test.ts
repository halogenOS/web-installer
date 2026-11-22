// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { ChunkOperationKind, Stage } from "../wasm/contract.ts";
import { CpuReplyKind, CpuTaskKind, readCpuReply, readCpuTask } from "./cpu_messages.ts";

test("a chunk to compress is read with a kind of chunk operation and its bytes", () => {
  const bytes = new Uint8Array([1, 2, 3]);
  for (const operation of Object.values(ChunkOperationKind)) {
    const task = { kind: CpuTaskKind.Compress, operation, bytes };
    assert.deepEqual(readCpuTask(task), task);
  }
});

test("a job is read as the object that the engine hands over", () => {
  const task = { kind: CpuTaskKind.Job, job: { build_image: { partition: "vendor" } } };
  assert.deepEqual(readCpuTask(task), task);
});

test("a task with an unknown kind, without bytes or with a job that is no object is not read", () => {
  const tasks = [
    { kind: CpuTaskKind.Compress, operation: "replace_zstd", bytes: new Uint8Array([1]) },
    { kind: CpuTaskKind.Compress, operation: ChunkOperationKind.ReplaceXz, bytes: [1] },
    { kind: CpuTaskKind.Job, job: "build_image" },
    { kind: CpuTaskKind.Job },
    { kind: "sleep" },
    null,
  ];
  for (const task of tasks) assert.equal(readCpuTask(task), undefined);
});

test("a reply of a processor worker is read with the fields of its kind", () => {
  const replies = [
    { kind: CpuReplyKind.Compressed, bytes: new Uint8Array([9]) },
    { kind: CpuReplyKind.JobDone, reply: { reply: null } },
    { kind: CpuReplyKind.JobRefused, failure: { cause: "The image differs.", next_step: "ReportText" } },
    { kind: CpuReplyKind.Failed, name: "RangeError", message: "The chunk is too large." },
    { kind: CpuReplyKind.Report, progress: { stage: Stage.Building, partition: "vendor", done: 1, total: 4 } },
  ];
  for (const reply of replies) assert.deepEqual(readCpuReply(reply), reply);
});

test("a reply without the fields of its kind is not read", () => {
  const replies = [
    { kind: CpuReplyKind.Compressed },
    { kind: CpuReplyKind.JobDone, reply: "null" },
    { kind: CpuReplyKind.JobRefused, failure: "The image differs." },
    { kind: CpuReplyKind.Failed, name: "RangeError" },
    { kind: CpuReplyKind.Report, progress: { stage: Stage.Building, done: 1, total: 4 } },
    { kind: "half_done", bytes: new Uint8Array([9]) },
    "compressed",
  ];
  for (const reply of replies) assert.equal(readCpuReply(reply), undefined);
});
