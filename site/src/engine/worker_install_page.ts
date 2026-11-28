// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import {
  PhoneLink,
  PhoneUnavailable,
  PhoneWatch,
  type PhoneId,
  type UsbSystem,
} from "../device/usb.ts";
import type { InstallPage, PhoneOpening } from "../wasm/contract.ts";
import { OpeningKind } from "../wasm/contract_constants.ts";
import { WorkerMessageKind } from "./messages.ts";
import { WorkerStoragePage, type StoragePorts } from "./worker_storage_page.ts";

export interface WorkerPorts extends StoragePorts {
  findUsb: () => UsbSystem;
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

  async openPhone(): Promise<PhoneOpening> {
    await this.#releaseRefusedPhone();
    return this.#openChosen(await this.#ports.phoneChosen(NEVER_ABORTED));
  }

  async #releaseRefusedPhone(): Promise<void> {
    const refused = this.#open;
    this.#open = undefined;
    refused?.watch.stop();
    await refused?.link.close();
  }

  async #openChosen(phone: PhoneId): Promise<PhoneOpening> {
    try {
      const usb = this.#ports.findUsb();
      const link = await PhoneLink.open(usb, phone);
      this.#open = { phone, link, watch: PhoneWatch.start(usb, phone) };
      return { [OpeningKind.Opened]: link };
    } catch (cause) {
      if (cause instanceof PhoneUnavailable) {
        return { [OpeningKind.Unavailable]: cause.problem };
      }
      throw cause;
    }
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
        this.#ports.phoneChosen(choiceGivenUp.signal),
      ]);
    } finally {
      choiceGivenUp.abort();
      open.watch.stop();
    }
    return this.#openChosen(phone);
  }

  showPhoneMessage(text: string): void {
    this.post({ kind: WorkerMessageKind.PhoneMessage, text });
  }
}
