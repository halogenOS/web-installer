// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { ROOMY_QUOTA, provideOriginPrivateFiles } from "../browser_doubles/origin_private_files.ts";
import {
  HttpStatus,
  bodyBrokenAfter,
  provideFetch,
  replyInTurn,
  servedFile,
  statusReply,
  type Reply,
  type SentRequest,
} from "../browser_doubles/web_requests.ts";
import type {
  FileDigest,
  PauseBeforeRetry,
  RangeArrival,
  StoredRange,
  TransferResult,
} from "../wasm/contract.ts";
import { TransferEnd, TransferFailureKind } from "../wasm/contract_constants.ts";
import { ReaderRecordDouble } from "../engine_doubles/reader_record_double.ts";
import { servedStoredFiles } from "../engine_doubles/served_stored_files.ts";
import { WorkerMessageKind, type WorkerMessage } from "./messages.ts";
import { WorkerStoragePage } from "./worker_storage_page.ts";

const IMAGE_HREF = "https://release.example/build/super.img";
const IMAGE = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);

class DigestDouble implements FileDigest {
  fed: number[] = [];
  frees = 0;

  restart(): void {
    this.fed = [];
  }

  update(piece: Uint8Array): void {
    this.fed.push(...piece);
  }

  received(): number {
    return this.fed.length;
  }

  free(): void {
    this.frees += 1;
  }
}

// The engine takes every byte of its claim of `claimLen` bytes and no byte past it.
class ArrivalDouble implements RangeArrival {
  readonly #claimLen: number;
  #taken = 0;
  frees = 0;

  constructor(claimLen: number) {
    this.#claimLen = claimLen;
  }

  take(piece: Uint8Array): number {
    const taken = Math.min(piece.length, this.#claimLen - this.#taken);
    this.#taken += taken;
    return taken;
  }

  free(): void {
    this.frees += 1;
  }
}

const PAUSE_ON_LOST_CONNECTION: PauseBeforeRetry = (failure) =>
  failure.kind === TransferFailureKind.Connection ? 0 : undefined;

interface StoragePageOnHost {
  page: WorkerStoragePage;
  sent: SentRequest[];
  posted: WorkerMessage[];
}

function pageOnHost(context: TestContext, reply: Reply): StoragePageOnHost {
  provideOriginPrivateFiles(context, ROOMY_QUOTA);
  const sent = provideFetch(context, reply);
  const posted: WorkerMessage[] = [];
  const page = new WorkerStoragePage({
    filesPicked: () => Promise.resolve([]),
    pauseBeforeRetry: PAUSE_ON_LOST_CONNECTION,
    post: (message) => posted.push(message),
    cpuPorts: [],
    readerRecord: new ReaderRecordDouble(),
    storedFiles: servedStoredFiles(),
  });
  return { page, sent, posted };
}

test("a download stores the body at its offset in the stored file and feeds every byte to the digest once", async (context) => {
  const { page } = pageOnHost(context, servedFile(IMAGE));
  const digest = new DigestDouble();
  await page.createFile("super.img", 12);
  assert.deepEqual(await page.download(IMAGE_HREF, { name: "super.img", offset: 2, size: IMAGE.length }, digest), {
    kind: TransferEnd.Received,
    value: IMAGE.length,
  });
  assert.deepEqual(page.file("super.img").read(0, 12), new Uint8Array([0, 0, ...IMAGE, 0, 0]));
  assert.deepEqual(digest.fed, [...IMAGE]);
  assert.equal(digest.frees, 1);
});

test("a download broken in the middle asks for the missing bytes and goes on with the digest and the file", async (context) => {
  const { page, sent, posted } = pageOnHost(
    context,
    replyInTurn(bodyBrokenAfter(IMAGE.slice(0, 3), HttpStatus.Ok), servedFile(IMAGE)),
  );
  const digest = new DigestDouble();
  await page.createFile("super.img", IMAGE.length);
  assert.deepEqual(await page.download(IMAGE_HREF, { name: "super.img", offset: 0, size: IMAGE.length }, digest), {
    kind: TransferEnd.Received,
    value: IMAGE.length,
  });
  assert.deepEqual(
    sent.map(({ headers }) => headers.get("range")),
    [null, "bytes=3-7"],
  );
  assert.deepEqual(page.file("super.img").read(0, IMAGE.length), IMAGE);
  assert.deepEqual(digest.fed, [...IMAGE]);
  assert.deepEqual(posted, [{ kind: WorkerMessageKind.Retrying, failedAttempts: 1 }]);
});

test("a host that answers the missing bytes with the whole file starts the digest and the file again", async (context) => {
  const whole: Reply = () => new Response(IMAGE, { status: HttpStatus.Ok });
  const { page } = pageOnHost(context, replyInTurn(bodyBrokenAfter(IMAGE.slice(0, 3), HttpStatus.Ok), whole));
  const digest = new DigestDouble();
  await page.createFile("super.img", IMAGE.length);
  assert.deepEqual(await page.download(IMAGE_HREF, { name: "super.img", offset: 0, size: IMAGE.length }, digest), {
    kind: TransferEnd.Received,
    value: IMAGE.length,
  });
  assert.deepEqual(page.file("super.img").read(0, IMAGE.length), IMAGE);
  assert.deepEqual(digest.fed, [...IMAGE]);
});

// The engine hands the stored first bytes of a file to the digest before the download starts.
function digestOfStoredStart(stored: Uint8Array): DigestDouble {
  const digest = new DigestDouble();
  digest.update(stored);
  return digest;
}

test("a download of a file whose first bytes are stored requests only the rest and stores it after them", async (context) => {
  const { page, sent } = pageOnHost(context, servedFile(IMAGE));
  const digest = digestOfStoredStart(IMAGE.slice(0, 3));
  await page.createFile("super.img", 3);
  page.fileFrom("super.img", 0).write(IMAGE.slice(0, 3));
  assert.deepEqual(await page.download(IMAGE_HREF, { name: "super.img", offset: 0, size: IMAGE.length }, digest), {
    kind: TransferEnd.Received,
    value: IMAGE.length,
  });
  assert.deepEqual(
    sent.map(({ headers }) => headers.get("range")),
    ["bytes=3-7"],
  );
  assert.deepEqual(page.file("super.img").read(0, IMAGE.length), IMAGE);
  assert.deepEqual(digest.fed, [...IMAGE]);
});

test("a host that answers the rest of a stored file with the whole file starts the digest and the file again", async (context) => {
  const whole: Reply = () => new Response(IMAGE, { status: HttpStatus.Ok });
  const { page } = pageOnHost(context, whole);
  const digest = digestOfStoredStart(IMAGE.slice(0, 3));
  await page.createFile("super.img", 3);
  page.fileFrom("super.img", 0).write(IMAGE.slice(0, 3));
  assert.deepEqual(await page.download(IMAGE_HREF, { name: "super.img", offset: 0, size: IMAGE.length }, digest), {
    kind: TransferEnd.Received,
    value: IMAGE.length,
  });
  assert.deepEqual(page.file("super.img").read(0, IMAGE.length), IMAGE);
  assert.deepEqual(digest.fed, [...IMAGE]);
});

// Known limitation: the page cannot tell a whole image from a slice of a store, so it never cuts a file back. The
// engine cuts a whole image back before it fetches the image again from byte 0.
test("a whole file answered for the rest of a stored file and broken early leaves the stored bytes past it", async (context) => {
  const { page } = pageOnHost(
    context,
    replyInTurn(bodyBrokenAfter(IMAGE.slice(0, 2), HttpStatus.Ok), statusReply(HttpStatus.RangeNotSatisfiable)),
  );
  const digest = digestOfStoredStart(IMAGE.slice(0, 5));
  await page.createFile("super.img", 5);
  page.fileFrom("super.img", 0).write(IMAGE.slice(0, 5));
  const end = await page.download(IMAGE_HREF, { name: "super.img", offset: 0, size: IMAGE.length }, digest);
  assert.equal(end.kind, TransferEnd.Failed);
  assert.equal(page.file("super.img").size(), 5);
  assert.deepEqual(digest.fed, [...IMAGE.slice(0, 2)]);
});

test("a host that has no range for the rest of a stored file fails the download and leaves the stored bytes", async (context) => {
  const { page } = pageOnHost(context, statusReply(HttpStatus.RangeNotSatisfiable));
  const digest = digestOfStoredStart(IMAGE.slice(0, 3));
  await page.createFile("super.img", 3);
  page.fileFrom("super.img", 0).write(IMAGE.slice(0, 3));
  assert.deepEqual(await page.download(IMAGE_HREF, { name: "super.img", offset: 0, size: IMAGE.length }, digest), {
    kind: TransferEnd.Failed,
    failure: { kind: TransferFailureKind.Status, status: HttpStatus.RangeNotSatisfiable, retryAfter: undefined },
  });
  assert.deepEqual(page.file("super.img").read(0, 3), IMAGE.slice(0, 3));
  assert.equal(page.file("super.img").size(), 3);
  assert.equal(digest.frees, 1);
});

test("a body longer than the download stores only its size and counts every byte it received", async (context) => {
  const { page } = pageOnHost(context, servedFile(IMAGE));
  await page.createFile("boot.img", 5);
  assert.deepEqual(await page.download(IMAGE_HREF, { name: "boot.img", offset: 0, size: 5 }, new DigestDouble()), {
    kind: TransferEnd.Received,
    value: IMAGE.length,
  });
  assert.equal(page.file("boot.img").size(), 5);
  assert.deepEqual(page.file("boot.img").read(0, 5), IMAGE.slice(0, 5));
});

test("a failed download frees the digest and returns the failure", async (context) => {
  const { page } = pageOnHost(context, statusReply(HttpStatus.NotFound));
  const digest = new DigestDouble();
  await page.createFile("boot.img", IMAGE.length);
  assert.deepEqual(await page.download(IMAGE_HREF, { name: "boot.img", offset: 0, size: IMAGE.length }, digest), {
    kind: TransferEnd.Failed,
    failure: { kind: TransferFailureKind.Status, status: HttpStatus.NotFound, retryAfter: undefined },
  });
  assert.equal(digest.frees, 1);
});

function storedBytesOf(result: TransferResult<StoredRange>): number | undefined {
  return result.kind === TransferEnd.Received ? result.value.stored : undefined;
}

test("a range download asks for its range and stores its bytes from their place", async (context) => {
  const { page, sent } = pageOnHost(context, servedFile(IMAGE));
  const arrival = new ArrivalDouble(4);
  await page.createFile("stock.7z", 6);
  const target = { name: "stock.7z", offset: 2, length: 4, storedAt: 1 };
  assert.equal(storedBytesOf(await page.downloadRange(IMAGE_HREF, target, arrival)), 4);
  assert.deepEqual(
    sent.map(({ headers }) => headers.get("range")),
    ["bytes=2-5"],
  );
  assert.deepEqual(page.file("stock.7z").read(0, 6), new Uint8Array([0, 3, 4, 5, 6, 0]));
  assert.equal(arrival.frees, 1);
});

test("a range download whose body breaks after its last byte stores the range with one request", async (context) => {
  const { page, sent } = pageOnHost(context, bodyBrokenAfter(IMAGE.slice(1, 6), HttpStatus.PartialContent));
  await page.createFile("stock.7z", 5);
  const target = { name: "stock.7z", offset: 1, length: 5, storedAt: 0 };
  assert.equal(storedBytesOf(await page.downloadRange(IMAGE_HREF, target, new ArrivalDouble(5))), 5);
  assert.equal(sent.length, 1);
  assert.deepEqual(page.file("stock.7z").read(0, 5), IMAGE.slice(1, 6));
});

test("a range download broken in the middle asks again only for the bytes it has not stored", async (context) => {
  const { page, sent } = pageOnHost(
    context,
    replyInTurn(bodyBrokenAfter(IMAGE.slice(1, 3), HttpStatus.PartialContent), servedFile(IMAGE)),
  );
  const arrival = new ArrivalDouble(5);
  await page.createFile("stock.7z", 5);
  const target = { name: "stock.7z", offset: 1, length: 5, storedAt: 0 };
  assert.equal(storedBytesOf(await page.downloadRange(IMAGE_HREF, target, arrival)), 5);
  assert.deepEqual(
    sent.map(({ headers }) => headers.get("range")),
    ["bytes=1-5", "bytes=3-5"],
  );
  assert.deepEqual(page.file("stock.7z").read(0, 5), IMAGE.slice(1, 6));
});
