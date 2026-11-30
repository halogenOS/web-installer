// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

export function createDomExceptionCheck<N extends string>(names: Readonly<Record<string, N>>) {
  const checkedNames: ReadonlySet<string> = new Set(Object.values(names));
  return <M extends N>(cause: unknown, name: M): cause is DOMException & { readonly name: M } =>
    cause instanceof DOMException && cause.name === name && checkedNames.has(name);
}
