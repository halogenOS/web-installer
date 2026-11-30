// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
const GIT_SHORT_COMMIT_LENGTH = 7;

export function shortCommit(commit: string): string {
  return commit.slice(0, GIT_SHORT_COMMIT_LENGTH);
}
