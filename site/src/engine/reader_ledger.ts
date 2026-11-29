// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

export function readerLimit(workers: number, unendedRunReaders: number | undefined): number {
  return unendedRunReaders === undefined ? workers : Math.max(1, Math.min(workers, unendedRunReaders - 1));
}

export interface ReaderJobEnd {
  packedBytes: number;
  started: number;
  ended: number;
  heldMemory: number;
}

interface ReaderJob {
  packedBytesPerMillisecond: number;
  started: number;
}

export class ReaderLedger<Worker> {
  readonly #limit: number;
  readonly #lastJobs = new Map<Worker, ReaderJob | undefined>();
  #unmeasuredNewestJoined: number | undefined;
  #rateBeforeNewest = 0;
  #grows = true;
  #largestReaderMemory = 0;

  constructor(limit: number) {
    this.#limit = limit;
  }

  readersAtOnce(): number {
    return Math.max(1, this.#lastJobs.size + (this.mayAdd() ? 1 : 0));
  }

  isReader(worker: Worker): boolean {
    return this.#lastJobs.has(worker);
  }

  readers(): number {
    return this.#lastJobs.size;
  }

  largestReaderMemory(): number {
    return this.#largestReaderMemory;
  }

  mayAdd(): boolean {
    return this.#grows && this.#unmeasuredNewestJoined === undefined && this.#lastJobs.size < this.#limit;
  }

  add(worker: Worker, at: number): void {
    this.#lastJobs.set(worker, undefined);
    this.#unmeasuredNewestJoined = at;
  }

  jobEnded(worker: Worker, { packedBytes, started, ended, heldMemory }: ReaderJobEnd): void {
    this.#largestReaderMemory = Math.max(this.#largestReaderMemory, heldMemory);
    this.#lastJobs.set(worker, { packedBytesPerMillisecond: packedBytes / (ended - started), started });
    if (this.#unmeasuredNewestJoined === undefined) return;
    const rate = this.#rateOfJobsStartedSince(this.#unmeasuredNewestJoined);
    if (rate === undefined) return;
    this.#unmeasuredNewestJoined = undefined;
    if (rate > this.#rateBeforeNewest) this.#rateBeforeNewest = rate;
    else this.#grows = false;
  }

  growFailed(worker: Worker): void {
    this.#lastJobs.delete(worker);
    this.#grows = false;
  }

  #rateOfJobsStartedSince(at: number): number | undefined {
    let rate = 0;
    for (const job of this.#lastJobs.values()) {
      if (job === undefined || job.started < at) return undefined;
      rate += job.packedBytesPerMillisecond;
    }
    return rate;
  }
}
