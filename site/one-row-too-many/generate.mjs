// Makes the sample in the browser. Nothing is uploaded and nothing is
// fetched: the rows come from sample.mjs, the file is a Blob in memory, and
// the SHA-256 is computed with the browser's own Web Crypto.

import { chunks, FILE_NAME, ROW_COUNT } from "./sample.mjs";

const button = document.getElementById("make-sample");
const status = document.getElementById("sample-status");
const expected = document.getElementById("expected-sha256").textContent.trim();
let objectUrl = null;

function hex(buffer) {
  return [...new Uint8Array(buffer)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

button.addEventListener("click", async () => {
  button.disabled = true;
  status.textContent = "Making the file…";
  try {
    const encoder = new TextEncoder();
    const parts = [];
    for (const text of chunks()) parts.push(encoder.encode(text));
    const blob = new Blob(parts, { type: "text/csv" });
    const sha256 = hex(await crypto.subtle.digest("SHA-256", await blob.arrayBuffer()));
    if (objectUrl) URL.revokeObjectURL(objectUrl);
    objectUrl = URL.createObjectURL(blob);

    status.replaceChildren();
    const link = document.createElement("a");
    link.href = objectUrl;
    link.download = FILE_NAME;
    link.textContent = `Save ${FILE_NAME}`;
    const line = document.createElement("span");
    const matches = sha256 === expected;
    line.textContent =
      ` ${blob.size.toLocaleString("en-US")} bytes, ${ROW_COUNT.toLocaleString("en-US")} lines. ` +
      `SHA-256 ${sha256}: ${matches ? "matches the value above." : "does not match the value above."}`;
    status.append(link, line);
  } catch (error) {
    status.textContent = `The file could not be made in this browser: ${error.message}`;
  } finally {
    button.disabled = false;
  }
});
