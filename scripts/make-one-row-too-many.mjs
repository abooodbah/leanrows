#!/usr/bin/env node
// Writes one-row-too-many.csv, the sample from
// https://abooodbah.github.io/leanrows/one-row-too-many/, and prints its
// size, line count and SHA-256. The rows come from the same module the page
// uses (site/one-row-too-many/sample.mjs), so the file is byte for byte the
// one the page makes in the browser.
//
// Usage: node scripts/make-one-row-too-many.mjs [output folder]

import { createHash } from "node:crypto";
import { createWriteStream } from "node:fs";
import { resolve } from "node:path";
import { once } from "node:events";
import { chunks, FILE_NAME, ROW_COUNT } from "../site/one-row-too-many/sample.mjs";

const path = resolve(process.argv[2] ?? ".", FILE_NAME);
const out = createWriteStream(path);
const hash = createHash("sha256");
let bytes = 0;
let lines = 0;
for (const text of chunks()) {
  const data = Buffer.from(text, "ascii");
  hash.update(data);
  bytes += data.length;
  for (const byte of data) if (byte === 0x0a) lines += 1;
  if (!out.write(data)) await once(out, "drain");
}
out.end();
await once(out, "finish");

if (lines !== ROW_COUNT) throw new Error(`expected ${ROW_COUNT} lines, wrote ${lines}`);
console.log(path);
console.log(`${bytes} bytes, ${lines} lines`);
console.log(`SHA-256 ${hash.digest("hex")}`);
