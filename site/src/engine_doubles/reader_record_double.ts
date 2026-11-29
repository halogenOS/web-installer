// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { ReaderRecord } from "../engine/cpu_ports.ts";

export class ReaderRecordDouble implements ReaderRecord {
  readonly readersOfLastRun: number | undefined;
  readonly recorded: number[] = [];
  refusal: DOMException | undefined;

  constructor(readersOfLastRun?: number) {
    this.readersOfLastRun = readersOfLastRun;
  }

  recordReaders(readers: number): void {
    if (this.refusal !== undefined) throw this.refusal;
    this.recorded.push(readers);
  }
}
