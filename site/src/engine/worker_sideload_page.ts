// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { ADB_INTERFACE, PhoneLink, type PhoneId, type UsbSystem } from "../device/usb.ts";
import type { PhoneOpening, SideloadPage } from "../wasm/contract.ts";
import { openingOf, openPhoneLink } from "./phone_opening.ts";
import { WorkerCompressionPage } from "./worker_compression_page.ts";
import type { StoragePorts } from "./worker_storage_page.ts";

export interface SideloadPorts extends StoragePorts {
  usbSystem: UsbSystem;
  phoneChosen: () => Promise<PhoneId>;
}

export class WorkerSideloadPage extends WorkerCompressionPage implements SideloadPage {
  readonly #ports: SideloadPorts;
  #link: PhoneLink | undefined;

  constructor(ports: SideloadPorts) {
    super(ports);
    this.#ports = ports;
  }

  async chosenPhone(): Promise<PhoneId> {
    await this.closePhone();
    return this.#ports.phoneChosen();
  }

  async openPhone(phone: PhoneId): Promise<PhoneOpening> {
    const opened = await openPhoneLink(this.#ports.usbSystem, phone, ADB_INTERFACE);
    if (opened instanceof PhoneLink) this.#link = opened;
    return openingOf(opened);
  }

  async closePhone(): Promise<void> {
    const link = this.#link;
    this.#link = undefined;
    await link?.close();
  }
}
