// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { OpeningKind, type ListedRelease, type PageLink, type PhoneOpening } from "../wasm/contract.ts";

export const RELEASE_TAG = "xos-17.0-20261119";
export const RELEASE_BUILD = "xos-17.0-20261119-guacamole";
export const RELEASE: ListedRelease = {
  tag: RELEASE_TAG,
  device: "guacamole",
  build: RELEASE_BUILD,
  series: undefined,
  fetches: [],
};

export function linkOf(opening: PhoneOpening): PageLink {
  assert.ok(OpeningKind.Opened in opening);
  return opening[OpeningKind.Opened];
}
