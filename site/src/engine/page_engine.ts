// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PhoneProblem } from "../device/usb.ts";
import { FetchedReleaseSite } from "../remote/release_site.ts";
import { RequestScheduler, monotonicMilliseconds } from "../remote/request_scheduler.ts";
import type { ReportRetry } from "../remote/transfer.ts";
import type { InstallFailure, ReleasesToChoose } from "../wasm/contract.ts";
import type init from "../wasm/web_installer_wasm.js";
import type {
  listReleases,
  pauseBeforeRetry,
  phoneProblemFailure,
  saveDialogFailure,
} from "../wasm/web_installer_wasm.js";
import { isInstallFailure } from "./install_failure.ts";

export interface PageEngineExports {
  init: typeof init;
  listReleases: typeof listReleases;
  pauseBeforeRetry: typeof pauseBeforeRetry;
  phoneProblemFailure: typeof phoneProblemFailure;
  saveDialogFailure: typeof saveDialogFailure;
}

export const ListingEnd = { Listed: "listed", Failed: "failed" } as const;

export type Listing =
  | ({ kind: typeof ListingEnd.Listed } & ReleasesToChoose)
  | { kind: typeof ListingEnd.Failed; failure: InstallFailure };

export class PageEngine {
  readonly #engine: PageEngineExports;

  constructor(engine: PageEngineExports) {
    this.#engine = engine;
  }

  async listPublishedReleases(linkedTag: string | undefined, reportRetry: ReportRetry): Promise<Listing> {
    await this.#engine.init();
    const site = new FetchedReleaseSite(
      this.#engine.pauseBeforeRetry,
      reportRetry,
      new RequestScheduler(monotonicMilliseconds),
    );
    try {
      return { kind: ListingEnd.Listed, ...(await this.#engine.listReleases(site, linkedTag)) };
    } catch (cause) {
      if (isInstallFailure(cause)) return { kind: ListingEnd.Failed, failure: cause };
      throw cause;
    }
  }

  async failureOfPhoneProblem(problem: PhoneProblem): Promise<InstallFailure> {
    await this.#engine.init();
    return this.#engine.phoneProblemFailure(problem);
  }

  async failureOfSaveDialog(): Promise<InstallFailure> {
    await this.#engine.init();
    return this.#engine.saveDialogFailure();
  }
}
