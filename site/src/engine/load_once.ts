// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { InitOutput } from "../wasm/contract.ts";

export type LoadEngine = () => Promise<void>;
export type InitEngine = (engine: WebAssembly.Module) => Promise<void>;
type GeneratedInit = (input: { module_or_path: WebAssembly.Module }) => Promise<InitOutput>;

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

export function initEngineWith(init: GeneratedInit): InitEngine {
  return async (engine) => {
    await init({ module_or_path: engine });
  };
}

export function loadEngineOnce(compileEngine: () => Promise<WebAssembly.Module>, init: InitEngine): LoadEngine {
  return loadOnce(async () => {
    await init(await compileEngine());
  });
}
