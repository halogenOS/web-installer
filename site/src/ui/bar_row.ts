// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { BarEdge } from "./bar_edge.ts";
import type { BarTone } from "./bar_tone.ts";

export const RowDetail = {
  Amount: "amount",
  WaitingFor: "waitingFor",
} as const;
export type RowDetail = (typeof RowDetail)[keyof typeof RowDetail];

export type BarRowDetail =
  | { kind: typeof RowDetail.Amount; amount: string }
  | { kind: typeof RowDetail.WaitingFor; awaitedRow: string };

export interface BarRow {
  share: number;
  tone: BarTone;
  fillFrom: BarEdge;
  state: string;
  detail?: BarRowDetail;
  checked: boolean;
}
