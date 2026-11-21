// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import type { TestContext } from "node:test";
import { provideGlobal } from "./globals.ts";

// Node reads a Blob only asynchronously, so a picked file of the test carries its bytes for the synchronous reader of
// a worker. Its slices follow Blob.slice, which clamps the range to the size of the file.
class BytesBlob extends Blob {
  readonly contents: Uint8Array<ArrayBuffer>;

  constructor(bytes: Uint8Array<ArrayBuffer>) {
    super([bytes]);
    this.contents = bytes;
  }

  override slice(start?: number, end?: number): BytesBlob {
    return new BytesBlob(this.contents.slice(start, end));
  }
}

export class BytesFile extends File {
  readonly #blob: BytesBlob;

  constructor(bytes: Uint8Array<ArrayBuffer>, name: string) {
    super([bytes], name);
    this.#blob = new BytesBlob(bytes);
  }

  override slice(start?: number, end?: number): BytesBlob {
    return this.#blob.slice(start, end);
  }
}

export function provideFileReaderSync(context: TestContext): void {
  provideGlobal(
    context,
    globalThis,
    "FileReaderSync",
    class {
      readAsArrayBuffer(blob: Blob): ArrayBuffer {
        assert.ok(blob instanceof BytesBlob);
        return blob.contents.slice().buffer;
      }
    },
  );
}
