// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

export class StorageRefusedError extends Error {
  override name = "StorageRefusedError";
  override readonly cause: Error;

  constructor(refusal: Error) {
    super(refusal.message);
    this.cause = refusal;
  }
}
