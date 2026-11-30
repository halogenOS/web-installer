// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { textOfThrownCause, thrownCauseOf } from "./reported_error.ts";

test("the text of a thrown cause is the name and message of an error, and any other value as text", () => {
  const causes = [new TypeError("The engine cannot read the page."), "The engine broke.", { engine: "broke" }];
  assert.deepEqual(
    causes.map((cause) => textOfThrownCause(thrownCauseOf(cause))),
    ["TypeError: The engine cannot read the page.", "The engine broke.", "[object Object]"],
  );
});
