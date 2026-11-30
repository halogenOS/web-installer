// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { channelDeliveringAtOnce } from "../browser_doubles/message_channels.ts";
import { BrowserFileSystemError, ROOMY_QUOTA, provideOriginPrivateFiles, storageRefusal } from "../browser_doubles/origin_private_files.ts";
import { FileSystemRefusal } from "./file_system_refusal.ts";
import { InstallStore } from "./install_store.ts";
import { UnreadableMessageError } from "../engine/messages.ts";
import { StorageRefusedError } from "./storage_refused_error.ts";
import { CallOutcomeKind, type CallAnswerMessage } from "./stored_file_calls.ts";
import { StoredFileClient, StoredFileClientClosedError } from "./stored_file_client.ts";
import { StoredFileCallError, StoredFileFailureKind, storedFileFailureOf } from "./stored_file_failure.ts";
import { StoredFileExchange, StoredFileRequestKind } from "./stored_file_exchange.ts";
import { answerStoredFilesOn } from "./stored_file_owner.ts";

interface ServedStore {
  store: InstallStore;
  files: StoredFileClient;
  connect: () => StoredFileClient;
}

function servedStore(): ServedStore {
  const store = new InstallStore();
  const connect = (): StoredFileClient => {
    const [held, asking] = channelDeliveringAtOnce();
    answerStoredFilesOn(held, store);
    return new StoredFileClient(asking);
  };
  return { store, files: connect(), connect };
}

function failureNamed(name: string, message: RegExp): (failure: unknown) => boolean {
  return (failure) => failure instanceof Error && failure.name === name && message.test(failure.message);
}

test("a worker reads the bytes that another worker stored, while that worker goes on writing the file", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const { files, connect } = servedStore();
  await files.create("stock-0-part-0.7z", 6);
  const writer = files.file("stock-0-part-0.7z");
  const reader = connect().file("stock-0-part-0.7z");
  writer.writeAt(0, new Uint8Array([1, 2]));
  const first = [...reader.read(0, 2)];
  writer.writeAt(4, new Uint8Array([5, 6]));
  assert.deepEqual([first, [...reader.read(0, 6)], reader.size()], [[1, 2], [1, 2, 0, 0, 5, 6], 6]);
});

test("each piece written through a sink is in the stored file once its write returns", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const { store, files } = servedStore();
  await files.create("vendor.img", 8);
  const sink = files.file("vendor.img").sinkFrom(4);
  const taken = sink.write(new Uint8Array([1, 2]));
  const storedAfterFirst = [...store.file("vendor.img").read(4, 2)];
  sink.write(new Uint8Array([3]));
  sink.flush();
  assert.deepEqual([taken, storedAfterFirst], [2, [1, 2]]);
  assert.deepEqual(store.file("vendor.img").read(0, 8), new Uint8Array([0, 0, 0, 0, 1, 2, 3, 0]));
});

test("a refused request throws with the name and message of the refusal, whether its reason fits the exchange or not", async (context) => {
  provideOriginPrivateFiles(context, 4);
  const { store, files } = servedStore();
  await files.create("boot.img", 4);
  assert.throws(() => files.size("dtbo.img"), failureNamed(Error.name, /no stored file dtbo.img/));
  assert.throws(
    () => files.write("boot.img", 2, new Uint8Array(200)),
    failureNamed(FileSystemRefusal.QuotaExceeded, /boot.img/),
  );
  assert.deepEqual(store.file("boot.img").read(0, 4), new Uint8Array(4));
});

test("a refused write whose reason does not fit the exchange runs once, and the reason comes with a request of its own", async (context) => {
  provideOriginPrivateFiles(context, 4);
  const store = new InstallStore();
  const [held, asking] = channelDeliveringAtOnce();
  answerStoredFilesOn(held, store);
  const asked: unknown[] = [];
  const files = new StoredFileClient({
    set onmessage(handler: ((event: MessageEvent<unknown>) => void) | null) {
      asking.onmessage = handler;
    },
    get onmessage() {
      return asking.onmessage;
    },
    postMessage(message: object) {
      asked.push("request" in message && typeof message.request === "object" && message.request !== null && "kind" in message.request ? message.request.kind : "call");
      asking.postMessage(message);
    },
  });
  await files.create("boot.img", 4);
  assert.throws(() => files.write("boot.img", 3, new Uint8Array(2)), failureNamed(FileSystemRefusal.QuotaExceeded, /boot.img/));
  assert.deepEqual(asked, ["call", StoredFileRequestKind.Write, StoredFileRequestKind.RefusalText]);
});

test("a request that cannot be read is refused in its exchange, and one without an exchange cannot be answered", (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const [held, asking] = channelDeliveringAtOnce();
  answerStoredFilesOn(held, new InstallStore());
  const exchange = StoredFileExchange.withRoom(64);
  const answers = [
    { kind: StoredFileRequestKind.Read, name: "boot.img", offset: -1, length: 2 },
    { kind: StoredFileRequestKind.Read, name: "boot.img", offset: 0, length: 65 },
    { kind: StoredFileRequestKind.Write, name: "boot.img", offset: 0.5, length: 2 },
    { kind: "truncate", name: "boot.img" },
  ].map((request) => exchange.ask((message) => {
    asking.postMessage({ ...message, request });
  }, { kind: StoredFileRequestKind.Size, name: "boot.img" }).kind);
  assert.deepEqual(answers, ["refused", "refused", "refused", "refused"]);
  assert.throws(() => {
    asking.postMessage({ request: { kind: StoredFileRequestKind.Size, name: "boot.img" } });
  }, { name: "UnreadableMessageError" });
});

test("a sealed file reads as the bytes stored before, and a removed file is gone", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const { files } = servedStore();
  await files.create("vendor.store", 3);
  files.write("vendor.store", 0, new Uint8Array([1, 2, 3]));
  const sealed = await files.seal("vendor.store");
  assert.deepEqual(new Uint8Array(await sealed.arrayBuffer()), new Uint8Array([1, 2, 3]));
  assert.deepEqual(await files.keep(["vendor.store"]), [{ name: "vendor.store", size: 3 }]);
  await files.remove("vendor.store");
  assert.deepEqual(await files.keep(["vendor.store"]), []);
  await assert.rejects(files.remove("vendor.store"), { name: BrowserFileSystemError.NotFound });
});

test("a list names every stored file with its size, sealed or still open", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const { files } = servedStore();
  await files.create("vendor.store", 3);
  await files.seal("vendor.store");
  await files.create("boot.img", 2);
  const listed = (await files.list()).sort((first, second) => first.name.localeCompare(second.name));
  assert.deepEqual(listed, [{ name: "boot.img", size: 2 }, { name: "vendor.store", size: 3 }]);
});

test("a call the worker refuses rejects as a failed call named after the refusal", async (context) => {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const { files } = servedStore();
  await assert.rejects(
    files.remove("vendor.store"),
    (failure) => failure instanceof StoredFileCallError && failure.name === BrowserFileSystemError.NotFound,
  );
});

test("a call whose worker threw a value that is not an error rejects as a failed call named Error with that value as text", async () => {
  const [answering, asking] = channelDeliveringAtOnce();
  const waiting = new StoredFileClient(asking).list();
  const answer: CallAnswerMessage = { id: 0, outcome: { kind: CallOutcomeKind.Failed, failure: storedFileFailureOf("The file broke.") } };
  answering.postMessage(answer);
  await assert.rejects(
    waiting,
    (failure) => failure instanceof StoredFileCallError && failure.name === Error.name && failure.message === "The file broke.",
  );
});

test("a call that meets the storage the browser refuses rejects as the refused storage, with the browser's refusal", async (context) => {
  const refusal = storageRefusal();
  provideOriginPrivateFiles(context, ROOMY_QUOTA).rejectGetDirectory(context);
  const { files } = servedStore();
  await assert.rejects(
    files.list(),
    (failure) =>
      failure instanceof StorageRefusedError &&
      failure.cause.name === refusal.name &&
      failure.cause.message === refusal.message,
  );
});

test("a failed answer without a failure, or whose failure has no kind, a kind outside the set, no report or a report that cannot be read, cannot be read and fails the waiting call", async () => {
  const report = { name: Error.name, message: "Gone." };
  const unreadable = [
    { kind: CallOutcomeKind.Failed, failure: { kind: `not ${Object.values(StoredFileFailureKind).join(" or ")}`, error: report } },
    { kind: CallOutcomeKind.Failed, failure: { error: report } },
    { kind: CallOutcomeKind.Failed, failure: { kind: StoredFileFailureKind.StorageRefused } },
    { kind: CallOutcomeKind.Failed, failure: { kind: StoredFileFailureKind.Thrown } },
    { kind: CallOutcomeKind.Failed, failure: { kind: StoredFileFailureKind.Thrown, error: { name: Error.name } } },
    { kind: CallOutcomeKind.Failed, error: report },
  ];
  for (const outcome of unreadable) {
    const [answering, asking] = channelDeliveringAtOnce();
    const waiting = new StoredFileClient(asking).list();
    assert.throws(() => {
      answering.postMessage({ id: 0, outcome });
    }, UnreadableMessageError);
    await assert.rejects(waiting, UnreadableMessageError);
  }
});

test("an answer that the page cannot read fails every call waiting for an answer", async () => {
  const [answering, asking] = channelDeliveringAtOnce();
  const files = new StoredFileClient(asking);
  const waiting = files.list();
  assert.throws(() => {
    answering.postMessage({ id: 0 });
  }, UnreadableMessageError);
  await assert.rejects(waiting, UnreadableMessageError);
});

test("a failed client rejects the call waiting for its answer and every later call with the cause", async () => {
  const [, asking] = channelDeliveringAtOnce();
  const files = new StoredFileClient(asking);
  const cause = new Error("The worker crashed.");
  const waiting = files.list();
  files.fail(cause);
  await assert.rejects(waiting, (failure) => failure === cause);
  await assert.rejects(files.keep([]), (failure) => failure === cause);
});

test("a closed client throws each later request at once without asking the worker, and rejects the call waiting for its answer and every later call", async () => {
  const asked: object[] = [];
  const files = new StoredFileClient({
    onmessage: null,
    postMessage: (message) => {
      asked.push(message);
    },
  });
  const waiting = files.list();
  files.close();
  await assert.rejects(waiting, StoredFileClientClosedError);
  const requests = [
    () => files.size("boot.img"),
    () => files.read("boot.img", 0, 1),
    () => {
      files.write("boot.img", 0, new Uint8Array([1]));
    },
    () => {
      files.flush("boot.img");
    },
  ];
  for (const request of requests) assert.throws(request, StoredFileClientClosedError);
  await assert.rejects(files.keep([]), StoredFileClientClosedError);
  assert.equal(asked.length, 1);
});
