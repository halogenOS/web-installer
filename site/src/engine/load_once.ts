// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { InitOutput } from "../wasm/contract.ts";

export type LoadEngine = () => Promise<void>;

// Every call shares the first load until it fails. A failed load is dropped, so the next call loads again.
export function loadOnce<T>(load: () => Promise<T>): () => Promise<T> {
  let loading: Promise<T> | undefined;
  return () => {
    loading ??= load().catch((cause: unknown) => {
      loading = undefined;
      throw cause;
    });
    return loading;
  };
}

export function loadEngineOnce(init: () => Promise<InitOutput>): LoadEngine {
  const load = loadOnce(init);
  return async () => {
    await load();
  };
}
