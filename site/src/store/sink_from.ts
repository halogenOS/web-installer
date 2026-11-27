// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PageSink } from "../wasm/contract.ts";

export interface WritesAtOffsets {
  writeAt(offset: number, bytes: Uint8Array): void;
  flush(): void;
}

export class SinkFrom implements PageSink {
  readonly #file: WritesAtOffsets;
  #end: number;

  constructor(file: WritesAtOffsets, offset: number) {
    this.#file = file;
    this.#end = offset;
  }

  write(bytes: Uint8Array): number {
    this.#file.writeAt(this.#end, bytes);
    this.#end += bytes.length;
    return bytes.length;
  }

  flush(): void {
    this.#file.flush();
  }
}
