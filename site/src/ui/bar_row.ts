// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { BarEdge } from "./bar_edge.ts";
import type { BarTone } from "./bar_tone.ts";

export const RowDetail = {
  Amount: "amount",
  WaitingFor: "waitingFor",
} as const;
export type RowDetail = (typeof RowDetail)[keyof typeof RowDetail];

export const RowProgress = {
  Waiting: "waiting",
  Running: "running",
  Checked: "checked",
} as const;
export type RowProgress = (typeof RowProgress)[keyof typeof RowProgress];

export type BarRowDetail =
  | { kind: typeof RowDetail.Amount; amount: string }
  | { kind: typeof RowDetail.WaitingFor; awaitedRow: string };

export const LABELLED_BAR_LIST_CLASS = "row:grid-cols-[minmax(7.5rem,max-content)_minmax(0,1fr)_10.5rem] row:gap-x-[1.1rem]";

export interface BarRow {
  share: number;
  tone: BarTone;
  fillFrom: BarEdge;
  state: string;
  detail?: BarRowDetail;
  progress: RowProgress;
}
