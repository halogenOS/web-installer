// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

export const PARTIAL_CONTENT = 206;

export const RANGE_UNIT = "bytes";

export interface ByteRange {
  offset: number;
  length: number;
}

export function lastByteOf(range: ByteRange): number {
  return range.offset + range.length - 1;
}

export function rangeHeader(range: ByteRange): string {
  return `${RANGE_UNIT}=${String(range.offset)}-${String(lastByteOf(range))}`;
}

export function contentRangeHeader(range: ByteRange, size: number): string {
  return `${RANGE_UNIT} ${String(range.offset)}-${String(lastByteOf(range))}/${String(size)}`;
}

// The satisfied form of Content-Range, https://www.rfc-editor.org/rfc/rfc9110#section-14.4 (read 2026-11-30).
const SATISFIED_CONTENT_RANGE = /^bytes (?<first>\d+)-(?<last>\d+)\/(?:\d+|\*)$/;

export function readContentRange(header: string): ByteRange | undefined {
  const bytes = SATISFIED_CONTENT_RANGE.exec(header)?.groups;
  if (bytes?.first === undefined || bytes.last === undefined) return undefined;
  const offset = Number(bytes.first);
  const length = Number(bytes.last) - offset + 1;
  return length > 0 ? { offset, length } : undefined;
}
