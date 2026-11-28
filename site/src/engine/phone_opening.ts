// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { PhoneLink, PhoneUnavailable, type PhoneId, type PhoneInterface, type UsbSystem } from "../device/usb.ts";
import type { PhoneOpening } from "../wasm/contract.ts";
import { OpeningKind } from "../wasm/contract_constants.ts";

export async function openPhoneLink(
  usb: UsbSystem,
  phone: PhoneId,
  spoken: PhoneInterface,
): Promise<PhoneLink | PhoneUnavailable> {
  try {
    return await PhoneLink.open(usb, phone, spoken);
  } catch (cause) {
    if (cause instanceof PhoneUnavailable) return cause;
    throw cause;
  }
}

export function openingOf(opened: PhoneLink | PhoneUnavailable): PhoneOpening {
  return opened instanceof PhoneLink ? { [OpeningKind.Opened]: opened } : { [OpeningKind.Unavailable]: opened.problem };
}
