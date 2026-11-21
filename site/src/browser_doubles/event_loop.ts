// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

// Every task queued before the turn has run once it ends. A test waits for it before it checks that something did not
// happen.
export function waitForEventLoopTurn(): Promise<void> {
  return new Promise((resolve) => setImmediate(resolve));
}

// node:test keeps waiting for a test whose promise nothing can settle any more. The wait fails instead once the event
// loop has nothing left to run, which Node signals with beforeExit. From then on node:test keeps the loop running until
// every test has ended, so only the first such wait in a test file fails.
export function failWhenIdle<T>(wait: Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const failIdle = (): void => {
      reject(new Error("The event loop has nothing left to run, so nothing can end the wait."));
    };
    process.once("beforeExit", failIdle);
    void wait.then(resolve, reject).finally(() => process.off("beforeExit", failIdle));
  });
}
