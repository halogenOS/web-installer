// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import type { Amount } from "../install/run_reports.ts";

const BYTES_PER_MEGABYTE = 1_000_000;

const WHOLE_MEGABYTES_FROM = 10;

const LANGUAGE = "en";

const NO_BREAK_SPACE = "\u00a0";

const PERCENT = new Intl.NumberFormat(LANGUAGE, { style: "percent", maximumFractionDigits: 0 });

export function shareOf({ done, total }: Amount): number {
  return total === 0 ? 1 : Math.min(done / total, 1);
}

export function formatShare(share: number): string {
  return PERCENT.format(share);
}

export function formatPercent(amount: Amount): string {
  return formatShare(shareOf(amount));
}

interface MegabyteTexts {
  done: string;
  total: string;
}

/** Both values of the amount in megabytes, rounded to the precision that the total sets. */
function megabytesOf({ done, total }: Amount): MegabyteTexts {
  const totalMegabytes = total / BYTES_PER_MEGABYTE;
  const format = new Intl.NumberFormat(LANGUAGE, {
    maximumFractionDigits: totalMegabytes < WHOLE_MEGABYTES_FROM ? 1 : 0,
  });
  return { done: format.format(done / BYTES_PER_MEGABYTE), total: format.format(totalMegabytes) };
}

function withUnit(number: string): string {
  return `${number}${NO_BREAK_SPACE}MB`;
}

export function formatMegabytes(amount: Amount): string {
  const { done, total } = megabytesOf(amount);
  return `${done} of ${withUnit(total)}`;
}

/** The amount as a share of a total that the run may not need in full. */
export function formatMegabytesOfUpTo(amount: Amount): string {
  const { done, total } = megabytesOf(amount);
  return `${withUnit(done)} of up to ${withUnit(total)}`;
}

/** The bytes of a work whose total is not known yet, in megabytes. */
export function formatMegabytesSoFar(bytes: number): string {
  const format = new Intl.NumberFormat(LANGUAGE, {
    maximumFractionDigits: bytes / BYTES_PER_MEGABYTE < WHOLE_MEGABYTES_FROM ? 1 : 0,
  });
  return withUnit(format.format(bytes / BYTES_PER_MEGABYTE));
}

export function formatSize(bytes: number): string {
  return withUnit(new Intl.NumberFormat(LANGUAGE).format(Math.ceil(bytes / BYTES_PER_MEGABYTE)));
}
