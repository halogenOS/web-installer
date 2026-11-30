// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
export const StripPanel = {
  ReadyMade: "ready-made",
  StockFiles: "stock-files",
} as const;
export type StripPanel = (typeof StripPanel)[keyof typeof StripPanel];
