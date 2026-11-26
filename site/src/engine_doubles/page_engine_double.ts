// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { InstallFailure, PauseBeforeRetry } from "../wasm/contract.ts";
import { TransferFailureKind, type PhoneProblem } from "../wasm/contract_constants.ts";
import type { PageEngineExports } from "../engine/page_engine.ts";
import { COMPILED_ENGINE } from "./compiled_engine.ts";

export class PageEngineDouble implements PageEngineExports {
  #loaded = false;

  listReleases: PageEngineExports["listReleases"] = () => Promise.resolve({ releases: [], unlistedTag: undefined });

  compileEngine = (): Promise<WebAssembly.Module> => Promise.resolve(COMPILED_ENGINE);

  init = (): Promise<void> => {
    this.#loaded = true;
    return Promise.resolve();
  };

  pauseBeforeRetry: PauseBeforeRetry = (failure) =>
    failure.kind === TransferFailureKind.Connection ? 0 : undefined;

  phoneProblemFailure = (problem: PhoneProblem): InstallFailure => {
    this.#requireLoaded();
    return { cause: `The phone cannot be used: ${problem}.`, nextStep: "Connect the phone again." };
  };

  saveDialogFailure = (): InstallFailure => {
    this.#requireLoaded();
    return { cause: "The save dialog failed.", nextStep: "Save the zip again." };
  };

  // A function of the generated engine fails until the engine is loaded.
  #requireLoaded(): void {
    if (!this.#loaded) throw new Error("The engine was called before it was loaded.");
  }
}
