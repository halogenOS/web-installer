// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { isRecord } from "./messages.ts";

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

export function readReportedError(value: unknown): ReportedError | undefined {
  if (!isRecord(value)) return undefined;
  const { name, message } = value;
  return typeof name === "string" && typeof message === "string" ? { name, message } : undefined;
}
