// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { PhoneId } from "../device/usb.ts";
import { WorkerMessageKind, type WorkerMessage } from "./messages.ts";
import { Waits } from "./waits.ts";

export class PhoneAsks {
  readonly #post: (message: WorkerMessage) => void;
  #ask = 0;
  #phones = new Waits<PhoneId>();

  constructor(post: (message: WorkerMessage) => void) {
    this.#post = post;
  }

  async takeChosenPhone(signal: AbortSignal): Promise<PhoneId> {
    const ask = this.#ask;
    try {
      const phone = await this.#phones.next(signal);
      this.#ask = ask + 1;
      this.#post({ kind: WorkerMessageKind.PhoneTaken, ask });
      return phone;
    } catch (abortReason) {
      this.#ask = ask + 1;
      this.#phones = new Waits();
      this.#post({ kind: WorkerMessageKind.PhoneAskGivenUp, ask });
      throw abortReason;
    }
  }

  receiveChosenPhone(phone: PhoneId, chosenForAsk: number): void {
    if (chosenForAsk === this.#ask) this.#phones.deliver(phone);
  }
}
