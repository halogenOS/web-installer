// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { TestContext } from "node:test";
import type { OriginPrivateFiles } from "./origin_private_files.ts";
import { provideLocksOfBlockedSiteData } from "./web_locks.ts";

// With cookies and site data blocked, Firefox 160 and Chromium 158 refuse getDirectory() and every lock request with a
// SecurityError, in the page and in a worker (measured 2026-11-29). Chromium answers persist() with false, and Firefox
// had not answered it after 5 seconds, as in a window without blocked data (measured 2026-11-30). The messages and the
// answer are those of Chromium.
export function blockSiteData(context: TestContext, files: OriginPrivateFiles): void {
  files.rejectGetDirectory(context);
  provideLocksOfBlockedSiteData(context);
}

export async function whileSiteDataBlocked(
  context: TestContext,
  files: OriginPrivateFiles,
  body: () => Promise<void>,
): Promise<void> {
  await context.test("with the data of the site blocked", async (blocked) => {
    blockSiteData(blocked, files);
    await body();
  });
}
