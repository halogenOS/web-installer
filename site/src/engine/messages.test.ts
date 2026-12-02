// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { OriginPrivateFiles, ROOMY_QUOTA, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import { PHONE_ID } from "../browser_doubles/web_usb.ts";
import { COMPILED_ENGINE } from "../engine_doubles/compiled_engine.ts";
import { RELEASE_BUILD, RELEASE_TAG } from "../engine_doubles/contract_fixtures.ts";
import { FileChoice } from "../store/package_file.ts";
import { StoredFilesUnavailable } from "../store/stored_files_unavailable.ts";
import {
  AskedFiles,
  AwaitedFileStateKind,
  BlockEdge,
  BuildStepKind,
  CheckVerdict,
  FlashSlot,
  PhoneAnswer,
  PhoneCheckKind,
  PhoneMode,
  PickStateKind,
  PlanStepKind,
  RefusalNextStepKind,
  Stage,
  UserspaceReadingKind,
} from "../wasm/contract_constants.ts";
import type { AwaitedFile, InstallFailure, InstallPlan, RefusalFailure } from "../wasm/contract.ts";
import { PageMessageKind, WorkerMessageKind, readPageMessage, readWorkerMessage } from "./messages.ts";
import { ThrownCauseKind } from "./reported_error.ts";
import { RunStopKind } from "./run_stop.ts";

const FAILURE: InstallFailure = { cause: "The phone left.", nextStep: "Plug the phone in again." };
const REFUSAL: RefusalFailure = { cause: FAILURE.cause, nextStep: { kind: RefusalNextStepKind.Text, text: FAILURE.nextStep } };
const PLAN: InstallPlan = {
  device: "guacamole",
  build: RELEASE_BUILD,
  shipped: ["boot"],
  built: ["vendor"],
  withStockFiles: [],
  sources: [{ repository: "maker/blobs", commit: "0123abcd" }],
  stockFiles: [{ file_name: "stock.zip", address: "https://release.example/stock.zip", sha256: "00", size: 7 }],
  install: [{ step: PlanStepKind.Flash, partition: "boot", logical: false, slot: FlashSlot.Current }],
  erasesOnWipe: true,
};

const ASKED_FILE: AwaitedFile["file"] = { file_name: "stock.zip", address: "https://release.example/stock.zip", sha256: "00", shown_size: "1 MB" };

test("a progress message is read when it has the fields of its stage", () => {
  const progresses = [
    { stage: Stage.Connecting },
    { stage: Stage.OpeningPhone },
    { stage: Stage.Checking },
    { stage: Stage.PhoneRestarting, into: PhoneMode.Fastbootd },
    { stage: Stage.PhoneChecked, verdict: CheckVerdict.Passed, reading: { check: PhoneCheckKind.Model, product: "OnePlus7Pro" } },
    {
      stage: Stage.PhoneChecked,
      verdict: CheckVerdict.Passed,
      reading: { check: PhoneCheckKind.Fastbootd, isUserspace: { kind: UserspaceReadingKind.Yes } },
    },
    {
      stage: Stage.PhoneChecked,
      verdict: CheckVerdict.Failed,
      reading: { check: PhoneCheckKind.Fastbootd, isUserspace: { kind: UserspaceReadingKind.Reported, value: "no" } },
    },
    { stage: Stage.PhoneChecked, verdict: CheckVerdict.Failed, reading: { check: PhoneCheckKind.Bootloader, unlocked: PhoneAnswer.No } },
    { stage: Stage.PhoneChecked, verdict: CheckVerdict.Failed, reading: { check: PhoneCheckKind.Slot, currentSlot: undefined } },
    { stage: Stage.PhoneChecked, verdict: CheckVerdict.Passed, reading: { check: PhoneCheckKind.Partitions, fit: { fitting: 12, count: 12 } } },
    { stage: Stage.PhoneChecked, verdict: CheckVerdict.Failed, reading: { check: PhoneCheckKind.Partitions, fit: undefined } },
    {
      stage: Stage.ChoosingFiles,
      groups: [
        { asked: AskedFiles.ReleaseFiles, files: [] },
        {
          asked: AskedFiles.StockFirmware,
          files: [
            { file: ASKED_FILE, state: { kind: AwaitedFileStateKind.Checking, picks: [0] } },
            { file: ASKED_FILE, state: { kind: AwaitedFileStateKind.Chosen } },
          ],
        },
      ],
      picks: [
        { pick: 0, name: "vendor.img.zst", state: { kind: PickStateKind.Checking } },
        { pick: 1, name: "notes.txt", state: { kind: PickStateKind.Refused, refusal: FAILURE } },
      ],
    },
    { stage: Stage.CheckingPickedFile, pick: 0, done: 1, total: 4 },
    { stage: Stage.PickedFilesAccepted },
    { stage: Stage.FetchingStockFirmware, downloaded: 3, block: 1, readFrom: BlockEdge.End },
    { stage: Stage.Building, partition: "vendor", done: 1, total: 4 },
    { stage: Stage.SeekingStockFiles, partition: "vendor", walked: 4 },
    {
      stage: Stage.Waiting,
      step: { kind: BuildStepKind.StockFiles, partition: "vendor" },
      awaited: { kind: BuildStepKind.ImageFiles, partition: "odm" },
    },
    {
      stage: Stage.Waiting,
      step: { kind: BuildStepKind.Image, partition: "vendor" },
      awaited: { kind: BuildStepKind.StockFirmware },
    },
    { stage: Stage.Waiting, step: { kind: BuildStepKind.Zip }, awaited: undefined },
    { stage: Stage.Installing, index: 0, count: 1, step: PLAN.install[0] },
    { stage: Stage.PhoneRefused, failure: REFUSAL, phoneMayShowInstallResult: false },
    { stage: Stage.PhoneRefused, failure: REFUSAL, phoneMayShowInstallResult: true },
    {
      stage: Stage.PhoneRefused,
      failure: { cause: FAILURE.cause, nextStep: { kind: RefusalNextStepKind.UseZip } },
      phoneMayShowInstallResult: false,
    },
    {
      stage: Stage.PhoneChecked,
      verdict: CheckVerdict.Failed,
      reading: { check: PhoneCheckKind.Fastbootd, isUserspace: { kind: UserspaceReadingKind.DidNotComeBack } },
    },
    { stage: Stage.Done, rebootUnconfirmed: undefined, filesKept: undefined },
    { stage: Stage.Done, rebootUnconfirmed: "unknown command", filesKept: FAILURE },
    { stage: Stage.PackageSaved, filesKept: undefined },
    { stage: Stage.PackageSaved, filesKept: FAILURE },
    { stage: Stage.ReleaseRead, ...PLAN },
    { stage: Stage.SendingPackage, done: 1, total: 4 },
    { stage: Stage.SideloadEnded, filesKept: undefined },
    { stage: Stage.SideloadEnded, filesKept: FAILURE },
  ];
  for (const progress of progresses) {
    assert.deepEqual(readWorkerMessage({ kind: WorkerMessageKind.Progress, progress }), {
      kind: WorkerMessageKind.Progress,
      progress,
    });
  }
});

test("a progress message that lacks a field of its stage, or names no stage, is not read", () => {
  const progresses = [
    { stage: Stage.Building, done: 1, total: 4 },
    { stage: Stage.ReleaseRead, ...PLAN, sources: [{ repository: "maker/blobs" }] },
    { stage: Stage.ReleaseRead, ...PLAN, erasesOnWipe: undefined },
    { stage: Stage.PhoneRestarting, into: "recovery" },
    { stage: Stage.PhoneRefused, failure: FAILURE, phoneMayShowInstallResult: false },
    { stage: Stage.PhoneRefused, failure: { cause: FAILURE.cause, nextStep: { kind: RefusalNextStepKind.Text } }, phoneMayShowInstallResult: false },
    {
      stage: Stage.PhoneChecked,
      verdict: CheckVerdict.Failed,
      reading: { check: PhoneCheckKind.Fastbootd, isUserspace: { kind: UserspaceReadingKind.Reported } },
    },
    { stage: Stage.PhoneChecked, verdict: CheckVerdict.Passed, reading: { check: PhoneCheckKind.Battery, socOk: "maybe" } },
    { stage: Stage.PhoneChecked, verdict: "unsure", reading: { check: PhoneCheckKind.Model, product: "OnePlus7Pro" } },
    { stage: Stage.PhoneChecked, verdict: CheckVerdict.Failed, reading: { check: PhoneCheckKind.Partitions, fit: { fitting: 11 } } },
    { stage: Stage.FetchingStockFirmware, downloaded: 3, block: 1, readFrom: "middle" },
    {
      stage: Stage.ChoosingFiles,
      groups: [{ asked: AskedFiles.ReleaseFiles, files: [] }],
      picks: [{ pick: 0, name: "notes.txt", state: { kind: PickStateKind.Refused, refusal: { cause: "lost" } } }],
    },
    { stage: Stage.ChoosingFiles, groups: [{ asked: "spare", files: [] }], picks: [] },
    {
      stage: Stage.ChoosingFiles,
      groups: [{ asked: AskedFiles.StockFirmware, files: [{ file: ASKED_FILE, state: { kind: AwaitedFileStateKind.Checking } }] }],
      picks: [],
    },
    {
      stage: Stage.ChoosingFiles,
      groups: [
        { asked: AskedFiles.StockFirmware, files: [{ file: ASKED_FILE, state: { kind: AwaitedFileStateKind.Checking, picks: [] } }] },
      ],
      picks: [],
    },
    { stage: Stage.CheckingPickedFile, done: 1, total: 4 },
    { stage: Stage.Waiting, step: { kind: BuildStepKind.Image }, awaited: { kind: BuildStepKind.StockFirmware } },
    { stage: Stage.Waiting, step: { kind: BuildStepKind.ImageFiles }, awaited: undefined },
    { stage: Stage.Waiting, step: { kind: BuildStepKind.Zip }, awaited: { kind: BuildStepKind.StockFiles } },
    { stage: Stage.SeekingStockFiles, partition: "vendor" },
    { stage: Stage.Waiting, step: { kind: BuildStepKind.Zip }, awaited: { kind: "nap" } },
    { stage: Stage.SendingPackage, done: 1 },
    { stage: "flying" },
  ];
  for (const progress of progresses) {
    assert.equal(readWorkerMessage({ kind: WorkerMessageKind.Progress, progress }), undefined);
  }
});

test("a retry, phone text, opened phone ask, taken phone, given-up phone ask or run stop message is read when it has its field", () => {
  const messages = [
    { kind: WorkerMessageKind.Retrying, failedAttempts: 2 },
    { kind: WorkerMessageKind.PhoneMessage, text: "erasing" },
    { kind: WorkerMessageKind.PhoneAskOpened, ask: 0 },
    { kind: WorkerMessageKind.PhoneTaken, ask: 0 },
    { kind: WorkerMessageKind.PhoneAskGivenUp, ask: 1 },
    { kind: WorkerMessageKind.RunStopped, stop: { kind: RunStopKind.Failed, failure: FAILURE } },
    {
      kind: WorkerMessageKind.RunStopped,
      stop: { kind: RunStopKind.StoredFilesUnavailable, reason: StoredFilesUnavailable.StorageRefused },
    },
    {
      kind: WorkerMessageKind.RunStopped,
      stop: { kind: RunStopKind.Thrown, cause: { kind: ThrownCauseKind.Error, error: { name: TypeError.name, message: "lost" } } },
    },
    { kind: WorkerMessageKind.RunStopped, stop: { kind: RunStopKind.Thrown, cause: { kind: ThrownCauseKind.NotAnError, text: "lost" } } },
  ];
  for (const message of messages) assert.deepEqual(readWorkerMessage(message), message);
});

test("a saved package is read with its progress and the stored zip, when page storage holds one", () => {
  const storedZip = new File([new Uint8Array([1])], "package.zip");
  const messages = [
    { kind: WorkerMessageKind.PackageSaved, progress: { stage: Stage.PackageSaved, filesKept: FAILURE }, storedZip },
    { kind: WorkerMessageKind.PackageSaved, progress: { stage: Stage.PackageSaved, filesKept: undefined }, storedZip: undefined },
  ];
  for (const message of messages) assert.deepEqual(readWorkerMessage(message), message);
});

test("a saved package with the progress of another stage or a stored zip that is no file is not read", () => {
  const messages = [
    { kind: WorkerMessageKind.PackageSaved, progress: { stage: Stage.SideloadEnded, filesKept: undefined }, storedZip: undefined },
    { kind: WorkerMessageKind.PackageSaved, progress: { stage: Stage.PackageSaved, filesKept: undefined }, storedZip: "package.zip" },
  ];
  for (const message of messages) assert.equal(readWorkerMessage(message), undefined);
});

test("a worker message with an unknown kind or a field of the wrong type is not read", () => {
  const messages = [
    { kind: WorkerMessageKind.Retrying, failedAttempts: "2" },
    { kind: WorkerMessageKind.PhoneMessage },
    { kind: WorkerMessageKind.PhoneAskOpened, ask: 0.5 },
    { kind: WorkerMessageKind.PhoneTaken },
    { kind: WorkerMessageKind.PhoneAskGivenUp, ask: "1" },
    { kind: WorkerMessageKind.RunStopped },
    { kind: WorkerMessageKind.RunStopped, stop: { kind: `not ${Object.values(RunStopKind).join(" or ")}` } },
    { kind: WorkerMessageKind.RunStopped, stop: { kind: RunStopKind.Failed, failure: { cause: "lost" } } },
    {
      kind: WorkerMessageKind.RunStopped,
      stop: { kind: RunStopKind.StoredFilesUnavailable, reason: `not ${Object.values(StoredFilesUnavailable).join(" or ")}` },
    },
    {
      kind: WorkerMessageKind.RunStopped,
      stop: { kind: RunStopKind.Thrown, cause: { kind: `not ${Object.values(ThrownCauseKind).join(" or ")}`, text: "lost" } },
    },
    { kind: WorkerMessageKind.RunStopped, stop: { kind: RunStopKind.Thrown, cause: { kind: ThrownCauseKind.Error, error: { name: TypeError.name } } } },
    { kind: WorkerMessageKind.RunStopped, stop: { kind: RunStopKind.Thrown, cause: { kind: ThrownCauseKind.NotAnError } } },
    { kind: "shout", text: "hello" },
    "progress",
    null,
  ];
  for (const message of messages) assert.equal(readWorkerMessage(message), undefined);
});

function storedFilesPort(context: TestContext): MessagePort {
  const channel = new MessageChannel();
  context.after(() => {
    channel.port1.close();
  });
  return channel.port1;
}

test("an install is read with its release and run inputs, and a choice of phone with the id of the phone and the ask it answers, and a report that the phone did not come back", (context) => {
  const storedFiles = storedFilesPort(context);
  const messages = [
    { kind: PageMessageKind.Install, releaseTag: RELEASE_TAG, engine: COMPILED_ENGINE, cpuPorts: [], storedFiles },
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0 },
    { kind: PageMessageKind.PhoneChosen, phone: { ...PHONE_ID, serialNumber: undefined }, ask: 2 },
    { kind: PageMessageKind.PhoneNotBack },
  ];
  for (const message of messages) assert.deepEqual(readPageMessage(message), message);
});

test("an install without a release tag, the compiled engine, the ports of the processor workers or the port for stored files, or a choice without a whole phone id or the ask it answers, is not read", (context) => {
  const storedFiles = storedFilesPort(context);
  const messages = [
    { kind: PageMessageKind.Install, engine: COMPILED_ENGINE, cpuPorts: [], storedFiles },
    { kind: PageMessageKind.Install, releaseTag: RELEASE_TAG, cpuPorts: [], storedFiles },
    { kind: PageMessageKind.Install, releaseTag: RELEASE_TAG, engine: COMPILED_ENGINE, storedFiles },
    { kind: PageMessageKind.Install, releaseTag: RELEASE_TAG, engine: COMPILED_ENGINE, cpuPorts: [] },
    { kind: PageMessageKind.PhoneChosen, phone: { vendorId: PHONE_ID.vendorId }, ask: 0 },
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID },
    { kind: PageMessageKind.PhoneChosen, phone: PHONE_ID, ask: 0.5 },
    { kind: PageMessageKind.PhoneChosen },
    { kind: "uninstall", phone: PHONE_ID },
  ];
  for (const message of messages) assert.equal(readPageMessage(message), undefined);
});

test("picked files are read only as a list of files", () => {
  const files = [new File([new Uint8Array([1])], "stock.zip")];
  assert.deepEqual(readPageMessage({ kind: PageMessageKind.FilesPicked, files }), {
    kind: PageMessageKind.FilesPicked,
    files,
  });
  assert.equal(readPageMessage({ kind: PageMessageKind.FilesPicked, files: ["stock.zip"] }), undefined);
});

test("a package to save is read with a chosen file or a name in page storage, a release tag, the compiled engine and its ports", async (context) => {
  const files = provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const file = await files.root.getFileHandle("package.zip", { create: true });
  const storedFiles = storedFilesPort(context);
  const message = {
    kind: PageMessageKind.SavePackage,
    target: { kind: FileChoice.Chosen, file },
    releaseTag: RELEASE_TAG,
    engine: COMPILED_ENGINE,
    cpuPorts: [storedFilesPort(context)],
    storedFiles,
  };
  const stored = { ...message, target: { kind: FileChoice.Stored, name: "package.zip" } };
  assert.deepEqual([readPageMessage(message), readPageMessage(stored)], [message, stored]);
  assert.equal(readPageMessage({ ...message, engine: new Uint8Array([0]) }), undefined);
  assert.equal(readPageMessage({ ...message, cpuPorts: [file] }), undefined);
  assert.equal(readPageMessage({ ...message, storedFiles: file }), undefined);
  assert.equal(readPageMessage({ ...message, target: { kind: FileChoice.Chosen, file: new OriginPrivateFiles(0).root } }), undefined);
  assert.equal(readPageMessage({ ...message, target: { kind: FileChoice.Stored, file } }), undefined);
});

test("a sideload is read with a release tag, the compiled engine and its ports", (context) => {
  const storedFiles = storedFilesPort(context);
  const message = { kind: PageMessageKind.Sideload, releaseTag: RELEASE_TAG, engine: COMPILED_ENGINE, cpuPorts: [], storedFiles };
  assert.deepEqual(readPageMessage(message), message);
  assert.equal(readPageMessage({ ...message, releaseTag: undefined }), undefined);
  assert.equal(readPageMessage({ ...message, engine: new Uint8Array([0]) }), undefined);
  assert.equal(readPageMessage({ ...message, storedFiles: undefined }), undefined);
});

test("a sideload of a saved zip is read with the zip file, the compiled engine and its ports", (context) => {
  const storedFiles = storedFilesPort(context);
  const zip = new File([new Uint8Array([1])], "package.zip");
  const message = { kind: PageMessageKind.SideloadSavedPackage, zip, engine: COMPILED_ENGINE, cpuPorts: [], storedFiles };
  assert.deepEqual(readPageMessage(message), message);
  assert.equal(readPageMessage({ ...message, zip: "package.zip" }), undefined);
  assert.equal(readPageMessage({ ...message, engine: new Uint8Array([0]) }), undefined);
  assert.equal(readPageMessage({ ...message, storedFiles: undefined }), undefined);
});
