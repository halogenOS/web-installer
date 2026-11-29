// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import {
  FASTBOOT_INTERFACE,
  isSamePhone,
  PhoneLink,
  PhoneWatch,
  type PhoneId,
  type UsbSystem,
} from "../device/usb.ts";
import type { InstallPage, PhoneOpening } from "../wasm/contract.ts";
import { WorkerMessageKind } from "./messages.ts";
import { openingOf, openPhoneLink } from "./phone_opening.ts";
import { WorkerStoragePage, type StoragePorts } from "./worker_storage_page.ts";

export interface WorkerPorts extends StoragePorts {
  usbSystem: UsbSystem;
  phoneChosen: (choiceGivenUp: AbortSignal) => Promise<PhoneId>;
}

const NEVER_ABORTED = new AbortController().signal;

interface OpenPhone {
  phone: PhoneId;
  link: PhoneLink;
  watch: PhoneWatch;
}

export class WorkerInstallPage extends WorkerStoragePage implements InstallPage {
  readonly #ports: WorkerPorts;
  #open: OpenPhone | undefined;

  constructor(ports: WorkerPorts) {
    super(ports);
    this.#ports = ports;
  }

  async chosenPhone(): Promise<PhoneId> {
    await this.#releaseRefusedPhone();
    return this.#ports.phoneChosen(NEVER_ABORTED);
  }

  async #releaseRefusedPhone(): Promise<void> {
    const refused = this.#open;
    this.#open = undefined;
    refused?.watch.stop();
    await refused?.link.close();
  }

  async openPhone(phone: PhoneId): Promise<PhoneOpening> {
    const { usbSystem } = this.#ports;
    const opened = await openPhoneLink(usbSystem, phone, FASTBOOT_INTERFACE);
    if (opened instanceof PhoneLink) this.#open = { phone, link: opened, watch: PhoneWatch.start(usbSystem, phone) };
    return openingOf(opened);
  }

  async reopenPhone(): Promise<PhoneOpening> {
    const open = this.#open;
    if (open === undefined) throw new Error("The phone was reopened before it was opened.");
    await open.link.close();
    const choiceGivenUp = new AbortController();
    let phone: PhoneId;
    try {
      phone = await Promise.race([
        open.watch.returned().then(() => open.phone),
        this.#phoneChosenAfterLeaving(open, choiceGivenUp.signal),
      ]);
    } finally {
      choiceGivenUp.abort();
      open.watch.stop();
    }
    return this.openPhone(phone);
  }

  // The restarting phone stays listed in its old mode until it leaves, so a choice of it before then waits for its return.
  async #phoneChosenAfterLeaving(open: OpenPhone, choiceGivenUp: AbortSignal): Promise<PhoneId> {
    const chosen = await this.#ports.phoneChosen(choiceGivenUp);
    if (isSamePhone(chosen, open.phone) && !open.watch.hasLeft) await open.watch.returned();
    return chosen;
  }

  showPhoneMessage(text: string): void {
    this.post({ kind: WorkerMessageKind.PhoneMessage, text });
  }
}
