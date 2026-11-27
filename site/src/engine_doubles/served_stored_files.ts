// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { channelDeliveringAtOnce } from "../browser_doubles/message_channels.ts";
import { InstallStore } from "../store/install_store.ts";
import { StoredFileClient } from "../store/stored_file_client.ts";
import { answerStoredFilesOn } from "../store/stored_file_owner.ts";

export function servedStoredFiles(store: InstallStore = new InstallStore()): StoredFileClient {
  const [held, asking] = channelDeliveringAtOnce();
  answerStoredFilesOn(held, store);
  return new StoredFileClient(asking);
}
