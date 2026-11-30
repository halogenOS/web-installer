// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { computed, reactive, ref, shallowRef, watch } from "vue";
import {
  ADB_INTERFACE,
  FASTBOOT_INTERFACE,
  PhoneUnavailable,
  requestPhone,
  usbAvailable,
  windowUsb,
  type ChosenPhone,
  type PhoneInterface,
} from "../device/usb.ts";
import { pageStopped } from "../engine/install_failure.ts";
import { InstallSession, type MessageOfOngoingRun } from "../engine/install_session.ts";
import { WorkerMessageKind } from "../engine/messages.ts";
import { ListingEnd, type Listing, type PageEngine } from "../engine/page_engine.ts";
import { failureOfRunStop, type RunStop } from "../engine/run_stop.ts";
import { requestPersistentStorage } from "../store/install_store.ts";
import { choosePackageFile, FileChoice, nameOfPackageFile, type PackageFile } from "../store/package_file.ts";
import { PhoneProblem, Stage } from "../wasm/contract_constants.ts";
import type { InstallFailure, ListedRelease, Progress } from "../wasm/contract.ts";
import { InstallMethod, InstallStep, METHODS, type PhoneMethod } from "./install_steps.ts";
import { useKeptDownloads } from "./kept_downloads_state.ts";
import { failureOfRefusal } from "./refusal_failure.ts";
import { emptyReports, recordProgress, type RunReports } from "./run_reports.ts";

export const Phase = {
  Choosing: "choosing",
  Running: "running",
  Installed: "installed",
  HandedOver: "handed_over",
  Saved: "saved",
  Stopped: "stopped",
} as const;
export type Phase = (typeof Phase)[keyof typeof Phase];

const LINKED_RELEASE_PARAMETER = "release";

function linkedReleaseTag(): string | undefined {
  const tag = new URLSearchParams(window.location.search).get(LINKED_RELEASE_PARAMETER);
  return tag === null || tag === "" ? undefined : tag;
}

export interface SavedZip {
  storedZip: File | undefined;
}

export type InstallFlowEngine = Pick<
  PageEngine,
  "listPublishedReleases" | "failureOfPhoneProblem" | "failureOfSaveDialog" | "compiledEngine"
>;

const SPOKEN_INTERFACE: Record<PhoneMethod, PhoneInterface> = {
  [InstallMethod.Flash]: FASTBOOT_INTERFACE,
  [InstallMethod.Sideload]: ADB_INTERFACE,
};

export interface PhoneRefusal {
  failure: InstallFailure;
  phoneMayShowInstallResult: boolean;
}

export interface ConnectScreen {
  method: PhoneMethod;
  connecting: boolean;
  refusal: PhoneRefusal | undefined;
}

function preventUnload(event: BeforeUnloadEvent): void {
  event.preventDefault();
}

export function useInstallFlow(engine: InstallFlowEngine) {
  const phase = ref<Phase>(Phase.Choosing);
  const listing = shallowRef<Listing | undefined>();
  const listingRetries = ref<number | undefined>();
  const chosen = shallowRef<ListedRelease | undefined>();
  const method = ref<InstallMethod>(InstallMethod.Zip);
  const packageFile = shallowRef<PackageFile | undefined>();
  const storedPackage = shallowRef<File | undefined>();
  const packageFileName = computed(() => {
    const file = packageFile.value;
    return file === undefined ? undefined : nameOfPackageFile(file);
  });
  const usbProblem = shallowRef<InstallFailure | undefined>();
  const zipProblem = shallowRef<InstallFailure | undefined>();
  const connectRefusal = shallowRef<PhoneRefusal | undefined>();
  const connectFailure = computed(() => connectRefusal.value?.failure);
  let lastOpenedPhoneAsk: number | undefined;
  const askOfPendingChoice = ref<number | undefined>();
  const chosenPhoneWithRun = ref(false);
  const riskAccepted = ref(false);
  const reports = reactive<RunReports>(emptyReports());
  const failure = shallowRef<InstallFailure | undefined>();
  const kept = useKeptDownloads();
  let session: InstallSession | undefined;

  const run = computed(() => METHODS[method.value]);

  watch(
    phase,
    (entered) => {
      if (entered === Phase.Choosing) void kept.read();
    },
    { immediate: true },
  );

  const savedZip = computed((): SavedZip | undefined =>
    phase.value === Phase.Saved ? { storedZip: storedPackage.value } : undefined,
  );

  const runStep = ref<InstallStep>(run.value.stepOfStage(reports.stage));
  const step = computed((): InstallStep => (phase.value === Phase.Choosing ? InstallStep.Release : runStep.value));

  const connectScreen = computed((): ConnectScreen | undefined => {
    const phoneMethod = method.value;
    if (phoneMethod === InstallMethod.Zip) return undefined;
    return { method: phoneMethod, connecting: askOfPendingChoice.value !== undefined || chosenPhoneWithRun.value, refusal: connectRefusal.value };
  });

  const writesToPhone = computed(
    () => reports.stage === Stage.Installing || reports.stage === Stage.Sending,
  );

  async function loadReleases(): Promise<void> {
    listing.value = undefined;
    listingRetries.value = undefined;
    try {
      listing.value = await engine.listPublishedReleases(linkedReleaseTag(), (failedAttempts) => {
        listingRetries.value = failedAttempts;
      });
    } catch (cause) {
      listing.value = { kind: ListingEnd.Failed, failure: pageStopped(String(cause)) };
      return;
    }
    if (listing.value.kind !== ListingEnd.Listed || listing.value.unlistedTag !== undefined) return;
    const [only, ...others] = listing.value.releases;
    if (only !== undefined && others.length === 0) chosen.value = only;
  }

  async function start(): Promise<void> {
    await loadReleases();
    if (listing.value?.kind !== ListingEnd.Listed) return;
    if (!usbAvailable(window)) {
      usbProblem.value = await engine.failureOfPhoneProblem(PhoneProblem.NoWebUsb);
    }
  }

  function end(next: Phase): void {
    session?.end();
    session = undefined;
    window.removeEventListener("beforeunload", preventUnload);
    phase.value = next;
  }

  function followRun(progress: Progress): void {
    if (progress.stage === Stage.PhoneRefused) {
      connectRefusal.value = {
        failure: failureOfRefusal(progress.failure),
        phoneMayShowInstallResult: progress.phoneMayShowInstallResult,
      };
      chosenPhoneWithRun.value = false;
    } else if (
      progress.stage === Stage.PhoneChecked ||
      progress.stage === Stage.Installing ||
      progress.stage === Stage.SendingPackage
    ) {
      connectRefusal.value = undefined;
    } else if (progress.stage === Stage.Done) end(Phase.Installed);
    else if (progress.stage === Stage.SideloadEnded) end(Phase.HandedOver);
    else if (progress.stage === Stage.PackageSaved) end(Phase.Saved);
  }

  function followProgress(progress: Progress): void {
    runStep.value = run.value.stepOfStage(progress.stage);
    recordProgress(reports, progress);
    followRun(progress);
  }

  function onMessage(message: MessageOfOngoingRun): void {
    switch (message.kind) {
      case WorkerMessageKind.Progress:
        followProgress(message.progress);
        break;
      case WorkerMessageKind.PackageSaved:
        storedPackage.value = message.storedZip;
        followProgress(message.progress);
        break;
      case WorkerMessageKind.PhoneAskOpened:
        lastOpenedPhoneAsk = message.ask;
        break;
      case WorkerMessageKind.PhoneTaken:
        endChoiceFor(message.ask);
        chosenPhoneWithRun.value = true;
        break;
      case WorkerMessageKind.PhoneAskGivenUp:
        endChoiceFor(message.ask);
        break;
      case WorkerMessageKind.Retrying:
        reports.failedAttempts = message.failedAttempts;
        break;
      case WorkerMessageKind.PhoneMessage:
        reports.phoneMessages.push(message.text);
        break;
    }
  }

  function endChoiceFor(ask: number): void {
    if (askOfPendingChoice.value === ask) askOfPendingChoice.value = undefined;
  }

  function stop(reason: InstallFailure): void {
    failure.value = reason;
    end(Phase.Stopped);
  }

  function stopRun(runStop: RunStop): void {
    stop(failureOfRunStop(runStop));
  }

  async function choosePhone(spoken: PhoneInterface): Promise<ChosenPhone | undefined> {
    try {
      return await requestPhone(windowUsb(window), spoken);
    } catch (cause) {
      if (!(cause instanceof PhoneUnavailable)) throw cause;
      connectRefusal.value = { failure: await engine.failureOfPhoneProblem(cause.problem), phoneMayShowInstallResult: false };
      return undefined;
    }
  }

  const events = {
    onMessage,
    onRunStopped: stopRun,
  };

  function begin(
    next: InstallMethod,
    target: PackageFile | undefined,
    start: () => InstallSession | RunStop,
    known: Partial<RunReports> = {},
  ): void {
    method.value = next;
    packageFile.value = target;
    Object.assign(reports, emptyReports(), known);
    runStep.value = run.value.stepOfStage(reports.stage);
    failure.value = undefined;
    connectRefusal.value = undefined;
    lastOpenedPhoneAsk = undefined;
    askOfPendingChoice.value = undefined;
    chosenPhoneWithRun.value = false;
    phase.value = Phase.Running;
    window.addEventListener("beforeunload", preventUnload);
    const started = start();
    if (started instanceof InstallSession) session = started;
    else stopRun(started);
  }

  function releaseToRun(): ListedRelease | undefined {
    const release = chosen.value;
    if (release !== undefined) void requestPersistentStorage();
    return release;
  }

  async function saveZip(): Promise<void> {
    const release = releaseToRun();
    if (release === undefined) return;
    const choice = await choosePackageFile(window, release.build);
    switch (choice.kind) {
      case FileChoice.Cancelled:
        return;
      case FileChoice.DialogFailed:
        zipProblem.value = await engine.failureOfSaveDialog();
        return;
      case FileChoice.Chosen:
      case FileChoice.Stored: {
        zipProblem.value = undefined;
        const compiled = await engine.compiledEngine();
        begin(InstallMethod.Zip, choice, () => InstallSession.savePackage(choice, release.tag, compiled, events));
      }
    }
  }

  async function flash(): Promise<void> {
    const release = releaseToRun();
    if (release === undefined) return;
    const compiled = await engine.compiledEngine();
    begin(InstallMethod.Flash, undefined, () => InstallSession.install(release.tag, compiled, events));
  }

  async function sideload(): Promise<void> {
    const release = releaseToRun();
    if (release === undefined) return;
    const compiled = await engine.compiledEngine();
    begin(InstallMethod.Sideload, undefined, () => InstallSession.sideload(release.tag, compiled, events));
  }

  // The zip of the saved run goes to the phone as it is, so the sideload starts at the phone with the plan of that zip.
  async function sideloadSavedZip(): Promise<void> {
    const zip = storedPackage.value;
    const { plan } = reports;
    if (phase.value !== Phase.Saved || zip === undefined) return;
    const compiled = await engine.compiledEngine();
    if (phase.value !== Phase.Saved) return;
    begin(
      InstallMethod.Sideload,
      undefined,
      () => InstallSession.sideloadSavedPackage(zip, compiled, events),
      { stage: Stage.Connecting, plan },
    );
  }

  async function handPhoneToRun(): Promise<void> {
    const screen = connectScreen.value;
    const ask = lastOpenedPhoneAsk;
    if (screen === undefined || ask === undefined || askOfPendingChoice.value !== undefined) return;
    askOfPendingChoice.value = ask;
    const phone = await choosePhone(SPOKEN_INTERFACE[screen.method]);
    if (phone === undefined) {
      endChoiceFor(ask);
      return;
    }
    connectRefusal.value = undefined;
    session?.choosePhone(phone.id, ask);
  }

  async function connect(): Promise<void> {
    if (riskAccepted.value) await handPhoneToRun();
  }

  function goToRelease(): void {
    method.value = InstallMethod.Zip;
    riskAccepted.value = false;
    phase.value = Phase.Choosing;
  }

  function pickFiles(files: File[]): void {
    if (session === undefined) return;
    session.pickFiles(files);
  }

  const START_AGAIN: Record<InstallMethod, () => void> = {
    [InstallMethod.Zip]: goToRelease,
    [InstallMethod.Flash]: () => void flash(),
    [InstallMethod.Sideload]: () => void sideload(),
  };

  return {
    phase,
    run,
    step,
    listing,
    listingRetries,
    chosen,
    method,
    packageFileName,
    savedZip,
    usbProblem,
    zipProblem,
    connectFailure,
    connectScreen,
    riskAccepted,
    reports,
    failure,
    writesToPhone,
    keptDownloads: kept.state,
    deletingKept: kept.deleting,
    start,
    saveZip,
    connect,
    choosePhoneAgain: handPhoneToRun,
    reportPhoneNotBack: () => {
      session?.reportPhoneNotBack();
    },
    pickFiles,
    flash,
    sideload,
    sideloadSavedZip,
    goToRelease,
    deleteKept: kept.remove,
    startAgain: () => {
      START_AGAIN[method.value]();
    },
    cancel: () => {
      end(phase.value);
      goToRelease();
    },
    endSession: () => {
      end(phase.value);
    },
  };
}
