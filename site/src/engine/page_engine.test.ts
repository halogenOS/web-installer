// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { provideGlobal } from "../browser_doubles/globals.ts";
import { HttpStatus, bodyBrokenAfter, provideFetch, replyInTurn } from "../browser_doubles/web_requests.ts";
import { RELEASE, RELEASE_TAG } from "../engine_doubles/contract_fixtures.ts";
import { PageEngineDouble } from "../engine_doubles/page_engine_double.ts";
import { PhoneProblem, TransferEnd } from "../wasm/contract_constants.ts";
import type { InstallFailure } from "../wasm/contract.ts";
import { ListingEnd, PageEngine } from "./page_engine.ts";

const NAMED_FAILURE: InstallFailure = { cause: "The release list cannot be read.", nextStep: "Reload the page." };

test("the listing contains the releases that the engine lists for the linked tag", async () => {
  const engine = new PageEngineDouble();
  const linkedTags: (string | null | undefined)[] = [];
  engine.listReleases = (_site, linkedTag) => {
    linkedTags.push(linkedTag);
    return Promise.resolve({ releases: [RELEASE], unlistedTag: undefined });
  };
  assert.deepEqual(await new PageEngine(engine).listPublishedReleases(RELEASE_TAG, () => undefined), {
    kind: ListingEnd.Listed,
    releases: [RELEASE],
    unlistedTag: undefined,
  });
  assert.deepEqual(linkedTags, [RELEASE_TAG]);
});

test("an install failure from the engine ends the listing as failed, and any other failure is rethrown", async () => {
  const engine = new PageEngineDouble();
  const pageEngine = new PageEngine(engine);
  engine.listReleases = () => Promise.reject(NAMED_FAILURE);
  assert.deepEqual(await pageEngine.listPublishedReleases(undefined, () => undefined), {
    kind: ListingEnd.Failed,
    failure: NAMED_FAILURE,
  });
  const thrown = new TypeError("The engine cannot read the site.");
  engine.listReleases = () => Promise.reject(thrown);
  await assert.rejects(pageEngine.listPublishedReleases(undefined, () => undefined), thrown);
});

test("the site retries after each pause that the engine returns, and the site sends each retry to the page", async (context) => {
  provideGlobal(context, globalThis, "location", new URL("https://install.example/"));
  provideFetch(context, replyInTurn(bodyBrokenAfter(new Uint8Array([0x5b]), HttpStatus.Ok), () => new Response("[]")));
  const engine = new PageEngineDouble();
  const fetched: string[] = [];
  engine.listReleases = async (site) => {
    const answer = await site.fetchReleases();
    assert.ok(answer.kind === TransferEnd.Received);
    fetched.push(answer.value);
    return { releases: [], unlistedTag: undefined };
  };
  const retries: number[] = [];
  await new PageEngine(engine).listPublishedReleases(undefined, (failedAttempts) => retries.push(failedAttempts));
  assert.deepEqual(fetched, ["[]"]);
  assert.deepEqual(retries, [1]);
});

test("the failures for a phone problem and for the save dialog come from the loaded engine", async () => {
  const engine = new PageEngineDouble();
  const pageEngine = new PageEngine(engine);
  assert.deepEqual(
    await pageEngine.failureOfPhoneProblem(PhoneProblem.Several),
    engine.phoneProblemFailure(PhoneProblem.Several),
  );
  assert.deepEqual(await pageEngine.failureOfSaveDialog(), engine.saveDialogFailure());
});
