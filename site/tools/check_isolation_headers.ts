// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { spawn, type ChildProcessByStdio } from "node:child_process";
import { readdir } from "node:fs/promises";
import { join, relative, sep } from "node:path";
import { createInterface } from "node:readline";
import type { Readable } from "node:stream";
import { CROSS_ORIGIN_ISOLATION_HEADERS } from "../src/cross_origin_isolation.ts";

const LISTENING = /^Listening on (?<address>\S+)$/;

const PATH_THE_SERVER_DOES_NOT_SERVE = "/a-path-the-installer-server-does-not-serve";

type Server = ChildProcessByStdio<null, Readable, null>;

function addressOnceListening(server: Server): Promise<URL> {
  return new Promise((resolve, reject) => {
    const lines = createInterface({ input: server.stdout });
    lines.on("line", (line) => {
      const address = LISTENING.exec(line)?.groups?.address;
      if (address !== undefined) resolve(new URL(address));
    });
    server.on("exit", (code, signal) => {
      reject(new Error(`The installer server ended (code ${String(code)}, signal ${String(signal)}) before it listened.`));
    });
  });
}

async function pathsOfFilesBelow(folder: string): Promise<string[]> {
  const entries = await readdir(folder, { recursive: true, withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile())
    .map((entry) => `/${relative(folder, join(entry.parentPath, entry.name)).split(sep).join("/")}`)
    .sort();
}

async function headersMissingAt(address: URL, path: string): Promise<string[]> {
  const response = await fetch(new URL(path, address));
  await response.body?.cancel();
  return Object.entries(CROSS_ORIGIN_ISOLATION_HEADERS)
    .filter(([name, value]) => response.headers.get(name) !== value)
    .map(([name, value]) => `${path} (status ${String(response.status)}) is served without ${name}: ${value}`);
}

const [serverBinary, publicFolder] = process.argv.slice(2);
if (serverBinary === undefined || publicFolder === undefined) {
  throw new Error("Usage: node check_isolation_headers.ts <installer server binary> <public folder>");
}
const server = spawn(serverBinary, [], {
  env: { ...process.env, NITRO_HOST: "127.0.0.1", NITRO_PORT: "0" },
  stdio: ["ignore", "pipe", "inherit"],
});
try {
  const address = await addressOnceListening(server);
  const paths = ["/", PATH_THE_SERVER_DOES_NOT_SERVE, ...(await pathsOfFilesBelow(publicFolder))];
  const missing = (await Promise.all(paths.map((path) => headersMissingAt(address, path)))).flat();
  if (missing.length > 0) throw new Error(`Responses without the cross-origin isolation headers:\n${missing.join("\n")}`);
  console.log(`${String(paths.length)} responses carry the cross-origin isolation headers.`);
} finally {
  server.kill();
}
