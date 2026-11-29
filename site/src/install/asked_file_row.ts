// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { shareOf } from "../ui/amounts.ts";
import { AwaitedFileStateKind } from "../wasm/contract_constants.ts";
import type { AwaitedFileState, PickId } from "../wasm/contract.ts";
import type { Amount } from "./run_reports.ts";

export type AskedFileRow =
  | { kind: typeof AwaitedFileStateKind.Open }
  | { kind: typeof AwaitedFileStateKind.Checking; slowestPickShare: number }
  | { kind: typeof AwaitedFileStateKind.Chosen };

export function askedFileRow(state: AwaitedFileState, checked: Partial<Record<PickId, Amount>>): AskedFileRow {
  if (state.kind !== AwaitedFileStateKind.Checking) return { kind: state.kind };
  const checkedShareOf = (pick: PickId): number => {
    const amount = checked[pick];
    return amount === undefined ? 0 : shareOf(amount);
  };
  const [first, ...others] = state.picks;
  return {
    kind: state.kind,
    slowestPickShare: others.reduce((lowest, pick) => Math.min(lowest, checkedShareOf(pick)), checkedShareOf(first)),
  };
}
