// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { BarEdge } from "./bar_edge.ts";
import { BarTone } from "./bar_tone.ts";

export const RowProgress = {
  Waiting: "waiting",
  Running: "running",
  Checked: "checked",
} as const;
export type RowProgress = (typeof RowProgress)[keyof typeof RowProgress];

export const LABELLED_BAR_LIST_CLASS = "row:grid-cols-[minmax(7.5rem,max-content)_minmax(0,1fr)_10.5rem] row:gap-x-[1.1rem]";

interface BarFill {
  share: number;
  tone: BarTone;
  fillFrom: BarEdge;
}

export type WaitingRow = BarFill & { progress: typeof RowProgress.Waiting; awaitedRow?: string; amount?: string };

export type StatedRow = BarFill & {
  progress: typeof RowProgress.Running | typeof RowProgress.Checked;
  state: string;
  amount?: string;
};

export type BarRow = WaitingRow | StatedRow;

export const WAITING_ROW: WaitingRow = {
  share: 0,
  tone: BarTone.Arriving,
  fillFrom: BarEdge.Start,
  progress: RowProgress.Waiting,
};

export const CHECKED_ROW: StatedRow = {
  share: 1,
  tone: BarTone.Writing,
  fillFrom: BarEdge.Start,
  state: "Checked",
  progress: RowProgress.Checked,
};
