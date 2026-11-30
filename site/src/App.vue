<!-- SPDX-FileCopyrightText: The halogenOS Project -->
<!-- SPDX-License-Identifier: GPL-3.0-only -->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, watch } from "vue";
import logoUrl from "../../website/public/logo.png";
import { pageEngine } from "./engine/page_engine_main.ts";
import { Phase, useInstallFlow } from "./install/install_flow.ts";
import { InstallStep } from "./install/install_steps.ts";
import { builtImagesChecked, chosenOfAsked, isAskOpen, phoneChecksOfStop } from "./install/run_reports.ts";
import { describeStep, RESULT_ON_PHONE } from "./install/step_text.ts";
import BuildImages from "./screens/BuildImages.vue";
import CheckPhone from "./screens/CheckPhone.vue";
import ChooseRelease from "./screens/ChooseRelease.vue";
import ConnectPhone from "./screens/ConnectPhone.vue";
import InstallDone from "./screens/InstallDone.vue";
import InstallStopped from "./screens/InstallStopped.vue";
import PrepareZip from "./screens/PrepareZip.vue";
import SendZip from "./screens/SendZip.vue";
import SideloadDone from "./screens/SideloadDone.vue";
import WriteImages from "./screens/WriteImages.vue";
import { formatMegabytes, formatPercent, formatShare } from "./ui/amounts.ts";
import DeployedCommit from "./ui/DeployedCommit.vue";
import PageBackdrop from "./ui/PageBackdrop.vue";
import StepRail from "./ui/StepRail.vue";
import PrivacyPolicy from "./ui/PrivacyPolicy.vue";
import { PRIVACY_POLICY_ADDRESS } from "./ui/privacy_policy.ts";
import { SCREEN_TITLE_ID } from "./ui/screen_title.ts";
import { StepState, type CurrentStepState } from "./ui/step_state.ts";
import ThemeSwitch from "./ui/ThemeSwitch.vue";
import { Stage } from "./wasm/contract_constants.ts";

const flow = useInstallFlow(pageEngine);
const { phase, step, reports } = flow;

const CHECKING_STAGES: readonly Stage[] = [Stage.Checking, Stage.PhoneRestarting, Stage.PhoneChecked];

const checkingPhone = computed(() => phase.value === Phase.Running && CHECKING_STAGES.includes(reports.stage));

const CURRENT_STEP_STATE: Record<Phase, CurrentStepState> = {
  [Phase.Choosing]: StepState.Current,
  [Phase.Running]: StepState.Current,
  [Phase.Installed]: StepState.Done,
  [Phase.HandedOver]: StepState.Done,
  [Phase.Saved]: StepState.Done,
  [Phase.Stopped]: StepState.Stopped,
};

// The zip screen sets its work beside its readout, so the card takes the width of the page there.
const zipWorkbench = computed(
  () =>
    step.value === InstallStep.Save &&
    flow.chosen.value !== undefined &&
    !(phase.value === Phase.Stopped && flow.failure.value !== undefined),
);

const LAYOUT_CLASS = {
  centred: {
    page: "rail:grid-cols-[minmax(1rem,1fr)_minmax(0,44rem)_minmax(1rem,1fr)] rail:grid-rows-[auto_minmax(0,1fr)]",
    rail: `rail:col-start-1 rail:mr-[clamp(2rem,4vw,4.5rem)] rail:justify-self-end
      rail:pt-[calc(var(--panel-top)+var(--panel-pad)+0.4rem)]`,
    main: "rail:row-start-2 rail:pt-(--panel-top) rail:pb-[clamp(1rem,3svh,2rem)]",
    card: "p-(--panel-pad)",
  },
  workbench: {
    page: "rail:grid-cols-[minmax(1rem,1fr)_minmax(0,74rem)_minmax(1rem,1fr)] rail:grid-rows-[auto_auto_minmax(0,1fr)]",
    rail: "rail:pt-0",
    main: "rail:pt-[0.9rem] rail:pb-[calc(var(--page-inset-y)+1.5rem)]",
    card: "overflow-hidden",
  },
} as const;
const layout = computed(() => (zipWorkbench.value ? LAYOUT_CLASS.workbench : LAYOUT_CLASS.centred));

const screenKey = computed(() => `${phase.value}:${step.value}:${checkingPhone.value}`);

watch(screenKey, async () => {
  await nextTick();
  document.getElementById(SCREEN_TITLE_ID)?.focus();
});

const activity = computed((): string => {
  if (phase.value !== Phase.Running) return "";
  if (isAskOpen(reports.fileWait)) {
    const { chosen, total } = chosenOfAsked(reports.fileWait.groups);
    return total === 1 ? `${chosen} of ${total} requested file chosen` : `${chosen} of ${total} requested files chosen`;
  }
  const images = builtImagesChecked(reports);
  if (step.value === InstallStep.Build && images !== undefined) {
    return `${images.done} of ${images.total} images built and checked`;
  }
  if (step.value === InstallStep.Save && images !== undefined) {
    const written = reports.packageWritten === undefined ? formatShare(0) : formatPercent(reports.packageWritten);
    return `${images.done} of ${images.total} images built and checked, ${written} of the zip written`;
  }
  if (step.value === InstallStep.Write && reports.packageSent !== undefined) {
    const sent = reports.packageSent;
    return sent.done === sent.total ? RESULT_ON_PHONE : `${formatMegabytes(sent)} sent to the phone`;
  }
  if (step.value === InstallStep.Write && reports.step !== undefined) {
    return `Step ${reports.step.index + 1} of ${reports.step.count}: ${describeStep(reports.step.step)}`;
  }
  return "";
});

onMounted(() => {
  void flow.start();
});

onBeforeUnmount(flow.endSession);
</script>

<template>
  <div
    :class="layout.page"
    class="relative isolate grid min-h-dvh grid-cols-[1rem_minmax(0,1fr)_1rem] grid-rows-[auto_auto_1fr]
           [--page-inset-x:clamp(1rem,3vw,2.5rem)] [--page-inset-y:clamp(0.85rem,2.2svh,2.2rem)]
           [--panel-pad:clamp(1.5rem,1rem+2vw,2.75rem)] [--panel-top:clamp(0rem,1vh,0.75rem)] rail:h-dvh"
  >
    <PageBackdrop />

    <header
      class="col-span-full flex min-h-(--field-clearance) flex-wrap items-start justify-between gap-x-4 gap-y-1
             px-(--page-inset-x) pt-(--page-inset-y) pb-3"
    >
      <p class="flex min-h-11 shrink-0 items-center gap-[0.7rem] text-wedge-ink">
        <img
          class="block h-auto w-[clamp(32px,4.4vw,42px)]"
          :src="logoUrl"
          alt=""
          width="512"
          height="349"
        >
        <span class="font-display text-[clamp(1.05rem,2.6vw,1.4rem)] leading-none font-light tracking-tight">
          halogenOS
        </span>
      </p>
      <div class="flex shrink-0 gap-3">
        <a
          class="flex items-center rounded-xl border border-border bg-surface px-4 text-sm whitespace-nowrap
                 text-on-surface-secondary hover:text-on-surface"
          :href="PRIVACY_POLICY_ADDRESS"
        >
          Privacy policy
        </a>
        <ThemeSwitch />
      </div>
    </header>

    <StepRail
      :class="layout.rail"
      class="col-start-2 row-start-2 justify-self-start pt-1"
      :steps="flow.run.value.steps"
      :current="step"
      :current-state="CURRENT_STEP_STATE[phase]"
      :across="zipWorkbench"
    />

    <main :class="layout.main" class="col-start-2 row-start-3 pt-4 pb-16 rail:min-h-0">
      <div
        :class="layout.card"
        class="rounded-2xl border border-border bg-surface text-on-surface rail:flex rail:max-h-full rail:flex-col
               rail:overflow-hidden"
      >
        <ChooseRelease
          v-if="phase === Phase.Choosing"
          v-model:chosen="flow.chosen.value"
          :listing="flow.listing.value"
          :retries="flow.listingRetries.value"
          :zip-problem="flow.zipProblem.value"
          :usb-problem="flow.usbProblem.value"
          :kept-downloads="flow.keptDownloads.value"
          :deleting-kept="flow.deletingKept.value"
          @save-zip="flow.saveZip"
          @flash="flow.flash"
          @sideload="flow.sideload"
          @reload="flow.start"
          @delete-kept="flow.deleteKept"
        />
        <InstallStopped
          v-else-if="phase === Phase.Stopped && flow.failure.value !== undefined"
          :failure="flow.failure.value"
          :build="reports.plan?.build"
          :phone-messages="reports.phoneMessages"
          :phone-checks="phoneChecksOfStop(reports, step)"
          :title="flow.run.value.stoppedTitle"
          :again-label="flow.run.value.againLabel"
          @again="flow.startAgain"
        />
        <CheckPhone
          v-else-if="checkingPhone && reports.plan !== undefined"
          :build="reports.plan.build"
          :checks="reports.phoneChecks"
          :restarting="reports.restarting"
          :chooser-failure="flow.connectFailure.value"
          @choose-again="flow.choosePhoneAgain"
          @phone-not-back="flow.reportPhoneNotBack"
          @cancel="flow.cancel"
        />
        <ConnectPhone
          v-else-if="step === InstallStep.Phone && flow.chosen.value !== undefined && flow.connectScreen.value !== undefined"
          v-model:risk-accepted="flow.riskAccepted.value"
          :release="flow.chosen.value"
          :screen="flow.connectScreen.value"
          @connect="flow.connect"
          @cancel="flow.cancel"
        />
        <BuildImages
          v-else-if="step === InstallStep.Build && flow.chosen.value !== undefined"
          :build="flow.chosen.value.build"
          :reports="reports"
          @pick="flow.pickFiles"
          @cancel="flow.cancel"
        />
        <PrepareZip
          v-else-if="zipWorkbench && flow.chosen.value !== undefined"
          :build="flow.chosen.value.build"
          :file-name="flow.packageFileName.value"
          :reports="reports"
          :saved="flow.savedZip.value"
          :usb-problem="flow.usbProblem.value"
          @pick="flow.pickFiles"
          @cancel="flow.cancel"
          @again="flow.goToRelease"
          @sideload="flow.sideloadSavedZip"
        />
        <SendZip
          v-else-if="step === InstallStep.Write && reports.plan !== undefined && reports.packageSent !== undefined"
          :build="reports.plan.build"
          :sent="reports.packageSent"
        />
        <WriteImages
          v-else-if="step === InstallStep.Write && reports.plan !== undefined && reports.step !== undefined"
          :plan="reports.plan"
          :current="reports.step"
          :sent="reports.sent"
          :phone-messages="reports.phoneMessages"
        />
        <InstallDone
          v-else-if="phase === Phase.Installed && reports.plan !== undefined && reports.end !== undefined"
          :build="reports.plan.build"
          :end="reports.end"
          :phone-messages="reports.phoneMessages"
          @again="flow.goToRelease"
        />
        <SideloadDone
          v-else-if="phase === Phase.HandedOver && reports.plan !== undefined"
          :build="reports.plan.build"
          :files-kept="reports.filesKept"
          @again="flow.goToRelease"
        />
      </div>
    </main>

    <DeployedCommit class="absolute bottom-(--page-inset-y) left-(--page-inset-x)" />
    <p class="sr-only" aria-live="polite">{{ activity }}</p>
    <PrivacyPolicy />
  </div>
</template>
