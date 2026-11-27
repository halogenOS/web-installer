// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { StoredFilePort } from "../store/stored_file_exchange.ts";

class PortDouble implements StoredFilePort {
  onmessage: ((event: MessageEvent<unknown>) => void) | null = null;
  other: PortDouble | undefined;

  postMessage(message: object): void {
    this.other?.onmessage?.(new MessageEvent("message", { data: structuredClone(message) }));
  }
}

export function channelDeliveringAtOnce(): [StoredFilePort, StoredFilePort] {
  const first = new PortDouble();
  const second = new PortDouble();
  first.other = second;
  second.other = first;
  return [first, second];
}
