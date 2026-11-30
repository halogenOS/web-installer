// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

// Git abbreviates a revision to 7 characters or more, as many as keep it unique, and Nix names a build of a tree with
// uncommitted changes by the abbreviated revision followed by "-dirty".
const REVISION = /^[0-9a-f]{7,40}(?:-dirty)?$/;

export function deployedCommitOf(revision: string | undefined): string | undefined {
  if (revision === undefined || revision === "") return undefined;
  if (!REVISION.test(revision)) {
    throw new Error(`DEPLOYED_COMMIT is "${revision}", which is not an abbreviated git commit revision.`);
  }
  return revision;
}
