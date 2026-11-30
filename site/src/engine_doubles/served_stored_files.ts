// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { TestContext } from "node:test";
import { channelDeliveringAtOnce } from "../browser_doubles/message_channels.ts";
import { InstallStore } from "../store/install_store.ts";
import { StoredFileClient } from "../store/stored_file_client.ts";
import { answerStoredFilesOn } from "../store/stored_file_owner.ts";

export function servedStoredFiles(store: InstallStore = new InstallStore()): StoredFileClient {
  const [held, asking] = channelDeliveringAtOnce();
  answerStoredFilesOn(held, store);
  return new StoredFileClient(asking);
}

export function storedFilesChannel(context: TestContext): MessageChannel {
  const channel = new MessageChannel();
  context.after(() => {
    channel.port1.close();
    channel.port2.close();
  });
  return channel;
}

export function servedStoredFilesPort(context: TestContext, store: InstallStore = new InstallStore()): MessagePort {
  const { port1, port2 } = storedFilesChannel(context);
  answerStoredFilesOn(port1, store);
  return port2;
}
