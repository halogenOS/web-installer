// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { isRecord } from "./posted_record.ts";

export interface ReportedError {
  name: string;
  message: string;
}

export function reportOf(cause: unknown): ReportedError {
  const failure = cause instanceof Error ? cause : new Error(String(cause));
  return { name: failure.name, message: failure.message };
}

export function errorOf({ name, message }: ReportedError): Error {
  const failure = new Error(message);
  failure.name = name;
  return failure;
}

export const ThrownCauseKind = {
  Error: "error",
  NotAnError: "not_an_error",
} as const;

export type ThrownCause =
  | { kind: typeof ThrownCauseKind.Error; error: ReportedError }
  | { kind: typeof ThrownCauseKind.NotAnError; text: string };

export function thrownCauseOf(cause: unknown): ThrownCause {
  return cause instanceof Error
    ? { kind: ThrownCauseKind.Error, error: reportOf(cause) }
    : { kind: ThrownCauseKind.NotAnError, text: String(cause) };
}

export function textOfThrownCause(thrown: ThrownCause): string {
  return thrown.kind === ThrownCauseKind.Error ? String(errorOf(thrown.error)) : thrown.text;
}

export function readThrownCause(value: unknown): ThrownCause | undefined {
  if (!isRecord(value)) return undefined;
  const { kind, error, text } = value;
  if (kind === ThrownCauseKind.NotAnError && typeof text === "string") return { kind, text };
  if (kind !== ThrownCauseKind.Error) return undefined;
  const reported = readReportedError(error);
  return reported === undefined ? undefined : { kind, error: reported };
}

export function readReportedError(value: unknown): ReportedError | undefined {
  if (!isRecord(value)) return undefined;
  const { name, message } = value;
  return typeof name === "string" && typeof message === "string" ? { name, message } : undefined;
}
