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

  async openPhone(): Promise<PhoneOpening> {
    await this.closePhone();
    const opened = await openPhoneLink(this.#ports.usbSystem, await this.#ports.phoneChosen(), ADB_INTERFACE);
    if (opened instanceof PhoneLink) this.#link = opened;
    return openingOf(opened);
  }

  async closePhone(): Promise<void> {
    const link = this.#link;
    this.#link = undefined;
    await link?.close();
  }
}
