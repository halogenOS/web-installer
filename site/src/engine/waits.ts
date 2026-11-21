// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

// A value that comes while nothing waits is kept for the next wait, and a newer value replaces it. The page can send a
// value before the run asks for it. When the caller aborts the signal, the wait rejects with the reason of the abort
// and leaves every later value to the next wait. A signal aborted before the wait begins leaves the kept value in place.
export class Waits<T> {
  readonly #resolvers = new Set<(value: T) => void>();
  #kept: { value: T } | undefined;

  next(signal: AbortSignal): Promise<T> {
    if (signal.aborted) return Promise.reject(signal.reason);
    const kept = this.#kept;
    this.#kept = undefined;
    if (kept !== undefined) return Promise.resolve(kept.value);
    return new Promise((resolve, reject) => {
      const giveUp = (): void => {
        this.#resolvers.delete(end);
        reject(signal.reason);
      };
      const end = (value: T): void => {
        signal.removeEventListener("abort", giveUp);
        resolve(value);
      };
      this.#resolvers.add(end);
      signal.addEventListener("abort", giveUp, { once: true });
    });
  }

  deliver(value: T): void {
    const resolvers = [...this.#resolvers];
    this.#resolvers.clear();
    if (resolvers.length === 0) this.#kept = { value };
    for (const resolve of resolvers) resolve(value);
  }
}
