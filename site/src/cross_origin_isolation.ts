// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

// Workers of the page share memory only where it is cross-origin isolated:
// https://html.spec.whatwg.org/multipage/structured-data.html#structuredserializeinternal (read 2026-11-27).
// require-corp blocks a response from another origin to a no-cors request that has no Cross-Origin-Resource-Policy,
// and credentialless lets it through when the request carries no credentials:
// https://fetch.spec.whatwg.org/#cross-origin-resource-policy-internal-check (read 2026-11-27).
export const CROSS_ORIGIN_ISOLATION_HEADERS = {
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Embedder-Policy": "credentialless",
} as const;
