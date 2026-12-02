// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { Stage } from "../wasm/contract_constants.ts";

export const InstallMethod = {
  Zip: "zip",
  Flash: "flash",
  Sideload: "sideload",
} as const;
export type InstallMethod = (typeof InstallMethod)[keyof typeof InstallMethod];

export const InstallStep = {
  Release: "release",
  Phone: "phone",
  Build: "build",
  Write: "write",
  Save: "save",
  Done: "done",
} as const;
export type InstallStep = (typeof InstallStep)[keyof typeof InstallStep];

export type PhoneMethod = typeof InstallMethod.Flash | typeof InstallMethod.Sideload;

export const STEP_LABEL: Record<InstallStep, string> = {
  [InstallStep.Release]: "Release",
  [InstallStep.Phone]: "Phone",
  [InstallStep.Build]: "Build",
  [InstallStep.Write]: "Install",
  [InstallStep.Save]: "Zip",
  [InstallStep.Done]: "Done",
};

const RunPart = {
  Build: "build",
  Zip: "zip",
  Phone: "phone",
  Write: "write",
  End: "end",
} as const;
type RunPart = (typeof RunPart)[keyof typeof RunPart];

const PART_OF_STAGE: Record<Stage, RunPart> = {
  [Stage.ReadingRelease]: RunPart.Build,
  [Stage.ReleaseRead]: RunPart.Build,
  [Stage.ChoosingFiles]: RunPart.Build,
  [Stage.CheckingPickedFile]: RunPart.Build,
  [Stage.PickedFilesAccepted]: RunPart.Build,
  [Stage.FetchingStockFirmware]: RunPart.Build,
  [Stage.StockFirmwareChecked]: RunPart.Build,
  [Stage.StockFirmwareBlockChecked]: RunPart.Build,
  [Stage.UnpackingStockImage]: RunPart.Build,
  [Stage.FetchingImages]: RunPart.Build,
  [Stage.FetchedImagesChecked]: RunPart.Build,
  [Stage.SeekingStockFiles]: RunPart.Build,
  [Stage.ReadingStockFiles]: RunPart.Build,
  [Stage.FetchingFiles]: RunPart.Build,
  [Stage.Building]: RunPart.Build,
  [Stage.ImageChecked]: RunPart.Build,
  [Stage.Waiting]: RunPart.Build,
  [Stage.WritingPackage]: RunPart.Zip,
  [Stage.Connecting]: RunPart.Phone,
  [Stage.OpeningPhone]: RunPart.Phone,
  [Stage.Checking]: RunPart.Phone,
  [Stage.PhoneRestarting]: RunPart.Phone,
  [Stage.PhoneChecked]: RunPart.Phone,
  [Stage.PhoneRefused]: RunPart.Phone,
  [Stage.Installing]: RunPart.Write,
  [Stage.Sending]: RunPart.Write,
  [Stage.SendingPackage]: RunPart.Write,
  [Stage.Done]: RunPart.End,
  [Stage.PackageSaved]: RunPart.End,
  [Stage.SideloadEnded]: RunPart.End,
};

type ZipRunPart = typeof RunPart.Build | typeof RunPart.Zip | typeof RunPart.End;
type FlashRunPart = typeof RunPart.Build | typeof RunPart.Phone | typeof RunPart.Write | typeof RunPart.End;

interface RunTexts {
  label: string;
  stoppedTitle: string;
  againLabel: string;
}

interface MethodRunEntry<Step extends InstallStep, Part extends RunPart> extends RunTexts {
  steps: readonly Step[];
  stepOfPart: Record<Part, NoInfer<Step>>;
}

export interface MethodRun extends RunTexts {
  steps: readonly InstallStep[];
  stepOfStage: (stage: Stage) => InstallStep;
}

function runOf<const Step extends InstallStep, Part extends RunPart>(
  method: InstallMethod,
  { stepOfPart, ...run }: MethodRunEntry<Step, Part>,
): MethodRun {
  const stepOfReachedPart: Partial<Record<RunPart, Step>> = stepOfPart;
  return {
    ...run,
    stepOfStage: (stage) => {
      const step = stepOfReachedPart[PART_OF_STAGE[stage]];
      if (step === undefined) throw new Error(`The engine reported the stage ${stage}, which a ${method} run never reaches.`);
      return step;
    },
  };
}

export const METHODS: Record<InstallMethod, MethodRun> = {
  [InstallMethod.Zip]: runOf(InstallMethod.Zip, {
    steps: [InstallStep.Release, InstallStep.Save],
    stepOfPart: {
      [RunPart.Build]: InstallStep.Save,
      [RunPart.Zip]: InstallStep.Save,
      [RunPart.End]: InstallStep.Save,
    } satisfies Record<ZipRunPart, InstallStep>,
    label: "Download the installable zip",
    stoppedTitle: "Zip stopped",
    againLabel: "Back to the releases",
  }),
  [InstallMethod.Flash]: runOf(InstallMethod.Flash, {
    steps: [InstallStep.Release, InstallStep.Build, InstallStep.Phone, InstallStep.Write, InstallStep.Done],
    stepOfPart: {
      [RunPart.Build]: InstallStep.Build,
      [RunPart.Phone]: InstallStep.Phone,
      [RunPart.Write]: InstallStep.Write,
      [RunPart.End]: InstallStep.Done,
    } satisfies Record<FlashRunPart, InstallStep>,
    label: "Flash over USB",
    stoppedTitle: "Install stopped",
    againLabel: "Run the install again",
  }),
  [InstallMethod.Sideload]: runOf(InstallMethod.Sideload, {
    steps: [InstallStep.Release, InstallStep.Save, InstallStep.Phone, InstallStep.Write, InstallStep.Done],
    stepOfPart: {
      [RunPart.Build]: InstallStep.Save,
      [RunPart.Zip]: InstallStep.Save,
      [RunPart.Phone]: InstallStep.Phone,
      [RunPart.Write]: InstallStep.Write,
      [RunPart.End]: InstallStep.Done,
    } satisfies Record<RunPart, InstallStep>,
    label: "Sideload over USB",
    stoppedTitle: "Sideload stopped",
    againLabel: "Run the sideload again",
  }),
};
