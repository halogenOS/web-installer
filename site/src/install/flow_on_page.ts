// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { TestContext } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import { provideGlobal } from "../browser_doubles/globals.ts";
import { OriginPrivateFiles, ROOMY_QUOTA, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { provideWorkersRunningStoredFilesInThread } from "../browser_doubles/stored_file_worker_in_thread.ts";
import { UsbSystemDouble } from "../browser_doubles/web_usb.ts";
import type { StartedWorkers, WorkerDouble } from "../browser_doubles/web_workers.ts";
import { WorkerMessageKind, type WorkerMessage } from "../engine/messages.ts";
import { ListingEnd, type Listing } from "../engine/page_engine.ts";
import { RunStopKind } from "../engine/run_stop.ts";
import { COMPILED_ENGINE } from "../engine_doubles/compiled_engine.ts";
import { RELEASE } from "../engine_doubles/contract_fixtures.ts";
import type { ReportRetry } from "../remote/transfer.ts";
import { runWithoutSession } from "../store/stored_file_locks.ts";
import { StoredFilesUnavailable } from "../store/stored_files_unavailable.ts";
import { PhoneProblem, RefusalNextStepKind, Stage } from "../wasm/contract_constants.ts";
import type { InstallFailure, ListedRelease, RefusalFailure } from "../wasm/contract.ts";
import { useInstallFlow, type InstallFlowEngine } from "./install_flow.ts";

export type InstallFlow = ReturnType<typeof useInstallFlow>;

export const NAMED_FAILURE: InstallFailure = { cause: "The phone stopped answering.", nextStep: "Connect the phone again." };
export const NAMED_REFUSAL: RefusalFailure = {
  cause: NAMED_FAILURE.cause,
  nextStep: { kind: RefusalNextStepKind.Text, text: NAMED_FAILURE.nextStep },
};
export const RUN_STOPPED_BY_NAMED_FAILURE: WorkerMessage = {
  kind: WorkerMessageKind.RunStopped,
  stop: { kind: RunStopKind.Failed, failure: NAMED_FAILURE },
};
export const RUN_STOPPED_BY_REFUSED_STORAGE: WorkerMessage = {
  kind: WorkerMessageKind.RunStopped,
  stop: { kind: RunStopKind.StoredFilesUnavailable, reason: StoredFilesUnavailable.StorageRefused },
};
export const SAVE_DIALOG_FAILURE: InstallFailure = { cause: "The save dialog failed.", nextStep: "Save the zip again." };

export function phoneProblemFailure(problem: PhoneProblem): InstallFailure {
  return { cause: `The phone cannot be used: ${problem}.`, nextStep: "Connect the phone again." };
}

export function listed(...releases: ListedRelease[]): Listing {
  return { kind: ListingEnd.Listed, releases, unlistedTag: undefined };
}

export class FlowEngineDouble implements InstallFlowEngine {
  readonly linkedTags: (string | undefined)[] = [];
  answerListing: (reportRetry: ReportRetry) => Promise<Listing> = () => Promise.resolve(listed(RELEASE));

  listPublishedReleases(linkedTag: string | undefined, reportRetry: ReportRetry): Promise<Listing> {
    this.linkedTags.push(linkedTag);
    return this.answerListing(reportRetry);
  }

  failureOfPhoneProblem(problem: PhoneProblem): Promise<InstallFailure> {
    return Promise.resolve(phoneProblemFailure(problem));
  }

  failureOfSaveDialog(): Promise<InstallFailure> {
    return Promise.resolve(SAVE_DIALOG_FAILURE);
  }

  compiledEngine(): Promise<WebAssembly.Module> {
    return Promise.resolve(COMPILED_ENGINE);
  }
}

export class PageWindowDouble extends EventTarget {
  readonly location = { search: "" };
  readonly navigator: object;
  showSaveFilePicker: ((options?: SaveFilePickerOptions) => Promise<FileSystemFileHandle>) | undefined = undefined;

  constructor(navigator: object) {
    super();
    this.navigator = navigator;
  }

  asksBeforeLeaving(): boolean {
    const leaving = new Event("beforeunload", { cancelable: true });
    this.dispatchEvent(leaving);
    return leaving.defaultPrevented;
  }
}

export interface FlowOnPage {
  flow: InstallFlow;
  engine: FlowEngineDouble;
  usbSystem: UsbSystemDouble;
  page: PageWindowDouble;
  workers: StartedWorkers;
  files: OriginPrivateFiles;
}

function waitForStoredFileWorkToEnd(): Promise<void> {
  return runWithoutSession(() => Promise.resolve());
}

export function flowOnPage(context: TestContext, navigator?: object): FlowOnPage {
  const engine = new FlowEngineDouble();
  let endSession = (): void => undefined;
  // A session shares its locks with every later test of the file, so it ends with its test, while the page is there.
  context.after(() => {
    endSession();
  });
  context.after(waitForStoredFileWorkToEnd);
  const usbSystem = new UsbSystemDouble([]);
  const page = new PageWindowDouble(navigator ?? { usb: usbSystem });
  provideGlobal(context, globalThis, "window", page);
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  provideGlobal(context, globalThis.navigator, "hardwareConcurrency", 1);
  provideGlobal(context, globalThis, "crossOriginIsolated", true);
  context.mock.timers.enable({ apis: ["setTimeout"] });
  const workers = provideWorkersRunningStoredFilesInThread(context);
  const flow = useInstallFlow(engine);
  endSession = flow.endSession;
  return { flow, engine, usbSystem, page, workers, files };
}

export function askForThePhone(engineWorker: WorkerDouble): void {
  engineWorker.sendToPage({ kind: WorkerMessageKind.Progress, progress: { stage: Stage.Connecting } });
}

export function openThePhoneAsk(engineWorker: WorkerDouble, ask: number): void {
  engineWorker.sendToPage({ kind: WorkerMessageKind.PhoneAskOpened, ask });
}

export function takeThePhone(engineWorker: WorkerDouble, ask: number): void {
  engineWorker.sendToPage({ kind: WorkerMessageKind.PhoneTaken, ask });
}

export function giveUpThePhoneAsk(engineWorker: WorkerDouble, ask: number): void {
  engineWorker.sendToPage({ kind: WorkerMessageKind.PhoneAskGivenUp, ask });
}

// The worker holding the stored files of a session stops once the stopped engine worker of the session says that it
// ended, as the engine worker does once the stop leaves it nothing to ask.
export async function endStoppedEngines(workers: StartedWorkers): Promise<void> {
  for (const engine of workers.engines()) {
    if (engine.stopped) engine.sendToPage({ kind: WorkerMessageKind.Ended });
  }
  await waitForEventLoopTurn();
}

export function rolesOfWorkersNotEnded(workers: WorkerDouble[]): WorkerDouble["role"][] {
  return workers.filter((worker) => !worker.ended).map((worker) => worker.role);
}
