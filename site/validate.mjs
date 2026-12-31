#!/usr/bin/env node

import { readFile, stat } from "node:fs/promises";
import { createHash } from "node:crypto";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const siteRoot = dirname(fileURLToPath(import.meta.url));
const indexPath = resolve(siteRoot, "index.html");
const cssPath = resolve(siteRoot, "styles.css");
const html = await readFile(indexPath, "utf8");
const css = await readFile(cssPath, "utf8");
const failures = [];

for (const required of [
  ".nojekyll",
  "index.html",
  "robots.txt",
  "sitemap.xml",
  "styles.css",
  "assets/leanrows-app.png",
  "assets/leanrows-icon.png",
  "assets/leanrows-icon.svg",
  "assets/leanrows-20m-rows.webp",
  "assets/social-preview.png",
  "open-csv-too-large-for-excel/index.html",
  "one-row-too-many/index.html",
  "one-row-too-many/sample.mjs",
  "for-it/index.html",
  "assets/leanrows-macos.png",
]) {
  try {
    const entry = await stat(resolve(siteRoot, required));
    if (!entry.isFile()) failures.push(`required path is not a file: ${required}`);
  } catch {
    failures.push(`missing required site file: ${required}`);
  }
}

function requireMatch(value, pattern, message) {
  if (!pattern.test(value)) failures.push(message);
}

requireMatch(html, /^<!doctype html>/i, "index.html must start with an HTML5 doctype");
requireMatch(html, /<html\s+lang="en">/i, "the document language must be declared");
requireMatch(html, /<meta\s+name="viewport"/i, "the viewport meta tag is required");
requireMatch(html, /<meta\s+name="description"/i, "a meta description is required");
requireMatch(html, /<script\s+type="application\/ld\+json">/i, "SoftwareApplication JSON-LD is required");
requireMatch(
  html,
  /<meta property="og:image" content="https:\/\/abooodbah\.github\.io\/leanrows\/assets\/social-preview\.png">/,
  "the Open Graph image must be the 1280x640 social preview, not the icon",
);
requireMatch(html, /<meta name="twitter:card" content="summary_large_image">/, "a large-image Twitter card is required");
requireMatch(html, /<section class="section capture-section" id="measured"/, "the measured 20 million row run must be on the page");
requireMatch(html, /20,000,001 rows and 1,511,717,002\s+bytes/, "the measured run must give its exact rows and bytes");
requireMatch(
  html,
  /<p class="hero-measure">\s*Excel stops at 1,048,576 rows\. LeanRows fully indexed a\s+20,000,001-row, 1\.5 GB CSV at a peak working set of\s+<a href="#measured">22 to 23 MiB<\/a>\.\s*<\/p>/,
  "the hero must state Excel's row limit and the measured 20,000,001-row run with its 22 to 23 MiB peak",
);
requireMatch(html, /src="assets\/leanrows-20m-rows\.webp"/, "the 20 million row capture must be rendered");
requireMatch(html, /<section class="section faq-section" id="faq"/, "the visible FAQ section is required");
requireMatch(html, /href="https:\/\/abooodbah\.github\.io\/leandoc\/"/i, "the page must link the LeanDoc site");
requireMatch(html, /href="https:\/\/abooodbah\.github\.io\/"/, "the page must link the Lean Apps hub");
requireMatch(
  html,
  /<section class="section evidence-section" id="linux" aria-labelledby="linux-title">/,
  "the Linux (preview) section is required",
);
requireMatch(html, /Linux \(preview\)/, "the Linux section must say the build is a preview");
requireMatch(html, /-linux-x86_64-preview\.deb/, "the Linux section must name the .deb");
requireMatch(html, /-linux-x86_64-preview\.AppImage/, "the Linux section must name the AppImage");
requireMatch(html, /GTK 4\.12 or\s+newer/, "the Linux section must give the GTK floor");
requireMatch(
  html,
  /<section class="section evidence-section" id="macos" aria-labelledby="macos-title">/,
  "the macOS (preview) section is required",
);
requireMatch(html, /macOS \(preview\)/, "the macOS section must say the build is a preview");
requireMatch(html, /-macos-universal-preview\.zip/, "the macOS section must name the universal ZIP");
requireMatch(html, /Open Anyway/, "the macOS section must explain Gatekeeper's Open Anyway");
requireMatch(html, /Privacy &amp; Security/, "the macOS section must say where Open Anyway is");
requireMatch(
  html,
  /brew install --cask abooodbah\/tap\/leanrows/,
  "the macOS section must give the Homebrew cask by its full name",
);
requireMatch(
  html,
  /<meta\s+name="description"[^>]*Excel \.xlsx/i,
  "the page description must say that LeanRows opens Excel .xlsx workbooks",
);
requireMatch(
  html,
  /Which formats does it open\?<\/h3>\s*<p>[^<]*(?:<code>[^<]*<\/code>[^<]*)*Excel <code>\.xlsx<\/code> workbooks/i,
  "the formats answer must list Excel .xlsx workbooks",
);
requireMatch(html, /<figure\s+class="app-capture">/i, "a real application-capture figure is required");
requireMatch(html, /src="assets\/leanrows-app\.png"/i, "the real application capture must be rendered");
requireMatch(html, /synthetic data/i, "the application capture must be identified as synthetic data");
requireMatch(
  html,
  /LeanRows v0.12.0 keeps the virtual owner-data grid/i,
  "the current interface description must identify v0.12.0 and its owner-data grid",
);
requireMatch(
  html,
  /Files open\s+as tabs in one window/i,
  "the current interface description must identify tabs in one window",
);
requireMatch(
  html,
  /responsive\s+top bar/i,
  "the current interface description must identify the responsive top bar",
);
requireMatch(
  html,
  /inline search/i,
  "the current interface description must identify inline search",
);
requireMatch(
  html,
  /System, Light,\s+Dark, Dim, and Dusk/i,
  "the current interface description must identify the supported appearance choices",
);
requireMatch(
  html,
  /System\s+follows the active Windows app theme/i,
  "the current interface description must define System appearance behavior",
);
requireMatch(
  html,
  /flat two-DIP\s+accent rule/i,
  "the current interface description must identify the flat progress treatment",
);
requireMatch(
  html,
  /Windows high contrast uses system colors/i,
  "the current interface description must identify the high-contrast fallback",
);
requireMatch(
  html,
  /exact 1180&times;720 capture of LeanRows built from\s+<code>main<\/code> in the Light theme on a GitHub Actions Windows runner;\s+the v0\.8\.0 release build gives the same image/i,
  "the application capture must identify the build it shows, its theme and where it was taken",
);
requireMatch(
  html,
  /Separator: semicolon \(detected\) \| Ready \| 1441 rows \| 115427 \/ 115427 bytes \| 100%/i,
  "the application capture must record its exact synthetic-fixture status",
);
requireMatch(
  html,
  /alt="LeanRows in the Light theme with two tabs of synthetic weather data open/i,
  "the application capture alternative text must identify the Light theme and its synthetic data",
);
requireMatch(
  html,
  /frozen local v0\.2\.0 candidate passed 25\/25 aggregate checks/i,
  "the evidence copy must identify the final-frozen local QA result",
);
requireMatch(
  html,
  /tagged release workflow separately\s+verifies the release commit, rebuild, quality gates, package checksum,\s+and published assets; the local receipt is not a substitute for that\s+tagged proof/i,
  "the evidence copy must distinguish local qualification from tagged proof",
);
requireMatch(
  html,
  /LeanRows is for viewing large row-based data files without loading\s+everything into memory\. LeanMark is for reading Markdown documents\s+in a clean, focused interface\. Both are read-only tools designed to\s+make local files easier to inspect without changing them\./i,
  "the footer must summarize the distinct LeanRows and LeanMark purposes",
);
requireMatch(
  html,
  /href="https:\/\/abooodbah\.github\.io\/leanmark\/"/i,
  "the footer must link to the LeanMark project site",
);
requireMatch(html, /<main\s+id="main-content">/i, "a named main landmark is required");
requireMatch(
  html,
  /<section class="section evidence-section" id="privacy" aria-labelledby="privacy-title">/,
  "the privacy policy section must keep its #privacy anchor",
);
requireMatch(
  html,
  /<h2 id="privacy-title">Privacy policy<\/h2>/,
  "the download page must carry a section titled Privacy policy",
);
requireMatch(
  html,
  /href="https:\/\/github\.com\/abooodbah\/leanrows#privacy-policy"/,
  "the privacy section must link to the README privacy policy, which the Store listing uses",
);
if (/signpath/i.test(html)) {
  failures.push("the SignPath Foundation application was declined; the page must not claim SignPath signing");
}
requireMatch(
  html,
  /This program will not transfer any\s+information to other networked systems unless specifically requested\s+by the user or the person installing or operating it\./,
  "the privacy policy statement is missing or changed",
);
requireMatch(
  html,
  /<strong>Uninstallation\.<\/strong> LeanRows is portable/,
  "the privacy section must explain uninstallation",
);
requireMatch(
  html,
  /href="https:\/\/apps\.microsoft\.com\/detail\/9NMV8GKJXSN0">Microsoft Store<\/a>/,
  "the page must link the Microsoft Store listing",
);
requireMatch(
  html,
  /<code>winget install --id 9NMV8GKJXSN0 --source msstore<\/code>/,
  "the page must give the winget command for the Microsoft Store build",
);
requireMatch(
  html,
  /<code>winget install abooodbah\.LeanRows<\/code>/,
  "the page must give the winget community package command",
);
requireMatch(
  html,
  /src="assets\/leanrows-20m-rows\.webp"\s+width="1400"\s+height="792"\s+fetchpriority="high"/,
  "the 20 million row capture is the largest image on the page and must load with fetchpriority high",
);
requireMatch(
  html,
  /<link rel="alternate" type="application\/atom\+xml" title="LeanRows releases" href="https:\/\/github\.com\/abooodbah\/leanrows\/releases\.atom">/,
  "the page must link the GitHub releases feed",
);
requireMatch(
  html,
  /href="open-csv-too-large-for-excel\/"/,
  "the page must link the open-csv-too-large-for-excel task page",
);
requireMatch(css, /:focus-visible\s*\{[^}]*outline:/s, "visible focus styles are required");
requireMatch(css, /prefers-reduced-motion:\s*reduce/i, "reduced-motion support is required");
requireMatch(css, /@media\s*\(max-width:\s*48rem\)/i, "mobile layout rules are required");
requireMatch(css, /@media\s*\(max-width:\s*64rem\)/i, "tablet layout rules are required");

const structuredDataMatch = html.match(
  /<script\s+type="application\/ld\+json">\s*([\s\S]*?)\s*<\/script>/i,
);
if (structuredDataMatch) {
  try {
    const structuredData = JSON.parse(structuredDataMatch[1]);
    if (structuredData["@type"] !== "SoftwareApplication") {
      failures.push("JSON-LD must describe a SoftwareApplication");
    }
    if (structuredData.name !== "LeanRows" || structuredData.softwareVersion !== "0.12.0") {
      failures.push("JSON-LD name and release version must match the product");
    }
    if ("codeRepository" in structuredData) {
      failures.push("JSON-LD codeRepository is not a SoftwareApplication property; use sameAs");
    }
    if ("aggregateRating" in structuredData || "review" in structuredData) {
      failures.push("JSON-LD must not carry ratings or reviews; there are none to show");
    }
    const sameAs = Array.isArray(structuredData.sameAs) ? structuredData.sameAs : [];
    for (const expected of [
      "https://github.com/abooodbah/leanrows",
      "https://apps.microsoft.com/detail/9NMV8GKJXSN0",
      "https://community.chocolatey.org/packages/leanrows",
    ]) {
      if (!sameAs.includes(expected)) failures.push(`JSON-LD sameAs must include ${expected}`);
    }
    if (structuredData.screenshot !== "https://abooodbah.github.io/leanrows/assets/leanrows-20m-rows.webp") {
      failures.push("JSON-LD screenshot must be the 20 million row capture shown on the page");
    }
    if (structuredData.downloadUrl !== "https://github.com/abooodbah/leanrows/releases/latest") {
      failures.push("JSON-LD downloadUrl must use the latest GitHub release");
    }
  } catch (error) {
    failures.push(`JSON-LD must contain valid JSON: ${error.message}`);
  }
}

const h1Count = (html.match(/<h1\b/gi) ?? []).length;
if (h1Count !== 1) failures.push(`expected exactly one h1; found ${h1Count}`);

try {
  const capture = await readFile(resolve(siteRoot, "assets/leanrows-app.png"));
  const pngSignature = "89504e470d0a1a0a";
  if (capture.length < 24 || capture.subarray(0, 8).toString("hex") !== pngSignature) {
    failures.push("the application capture must be a valid PNG file");
  } else {
    // Screenshots workflow run 47044005965, main build; see
    // docs/images/screenshot-source/README.md.
    const expectedCaptureBytes = 52202;
    const expectedCaptureSha256 =
      "c108551345b5203db92a843c78423ee17a3a408c786f0a42eee4e1cce9857b79";
    const captureWidth = capture.readUInt32BE(16);
    const captureHeight = capture.readUInt32BE(20);
    if (captureWidth !== 1180 || captureHeight !== 720) {
      failures.push(
        `the application capture must remain 1180x720; found ${captureWidth}x${captureHeight}`,
      );
    }
    if (capture.length !== expectedCaptureBytes) {
      failures.push(
        `the application capture must remain ${expectedCaptureBytes} bytes; found ${capture.length}`,
      );
    }
    const captureSha256 = createHash("sha256").update(capture).digest("hex");
    if (captureSha256 !== expectedCaptureSha256) {
      failures.push(
        `the application capture SHA-256 must remain ${expectedCaptureSha256}; found ${captureSha256}`,
      );
    }
  }
} catch (error) {
  failures.push(`the application capture could not be inspected: ${error.message}`);
}

try {
  const preview = await readFile(resolve(siteRoot, "assets/social-preview.png"));
  if (preview.readUInt32BE(16) !== 1280 || preview.readUInt32BE(20) !== 640) {
    failures.push("assets/social-preview.png must be 1280x640");
  }
} catch {
  // Reported above as a missing required file.
}

const sitemap = await readFile(resolve(siteRoot, "sitemap.xml"), "utf8");
requireMatch(sitemap, /<lastmod>\d{4}-\d{2}-\d{2}<\/lastmod>/, "sitemap.xml must give a lastmod date");
requireMatch(
  sitemap,
  /<loc>https:\/\/abooodbah\.github\.io\/leanrows\/open-csv-too-large-for-excel\/<\/loc>/,
  "sitemap.xml must list the open-csv-too-large-for-excel task page",
);

for (const page of ["one-row-too-many", "for-it"]) {
  requireMatch(
    sitemap,
    new RegExp(`<loc>https://abooodbah\\.github\\.io/leanrows/${page}/</loc>`),
    `sitemap.xml must list the ${page} page`,
  );
  requireMatch(html, new RegExp(`href="${page}/"`), `the page must link the ${page} page`);
}

// The pages beside index.html are plain HTML; check their own basics, local
// references and the hosts they link.
const pageHosts = {
  "open-csv-too-large-for-excel": [],
  // The sources the truncation explanation cites. Plain links; nothing loads from them.
  "one-row-too-many": ["https://www.theregister.com", "https://learn.microsoft.com", "https://support.microsoft.com"],
  // The Store listing, the winget manifests and the GitHub CLI manual. Plain links.
  "for-it": ["https://apps.microsoft.com", "https://cli.github.com", "https://community.chocolatey.org"],
};
const subpages = {};
for (const [page, extraHosts] of Object.entries(pageHosts)) {
  const taskDir = resolve(siteRoot, page);
  const taskHtml = await readFile(resolve(taskDir, "index.html"), "utf8").catch(() => "");
  subpages[page] = taskHtml;
  requireMatch(taskHtml, /^<!doctype html>/i, `${page}: the page must start with an HTML5 doctype`);
  requireMatch(
    taskHtml,
    new RegExp(`<link rel="canonical" href="https://abooodbah\\.github\\.io/leanrows/${page}/">`),
    `${page}: the page must declare its canonical URL`,
  );
  requireMatch(taskHtml, /<meta\s+name="description"/i, `${page}: the page needs a meta description`);
  if ((taskHtml.match(/<h1\b/gi) ?? []).length !== 1) failures.push(`${page}: the page must have exactly one h1`);
  for (const match of taskHtml.matchAll(/(?:href|src)="([^"#]+)"/g)) {
    const value = match[1];
    if (/^(?:https?:|mailto:|data:)/i.test(value)) continue;
    let localPath = resolve(taskDir, value.split(/[?#]/, 1)[0]);
    if (value.endsWith("/")) localPath = resolve(localPath, "index.html");
    if (!localPath.startsWith(siteRoot)) {
      failures.push(`${page}: reference escapes site/: ${value}`);
      continue;
    }
    try {
      const entry = await stat(localPath);
      if (!entry.isFile()) failures.push(`${page}: reference is not a file: ${value}`);
    } catch {
      failures.push(`${page}: missing local reference: ${value}`);
    }
  }
  const allowed = new Set(["https://github.com", "https://abooodbah.github.io", ...extraHosts]);
  for (const match of taskHtml.matchAll(/(?:href|src)="(https?:\/\/[^"/]+)/g)) {
    if (!allowed.has(match[1])) failures.push(`${page}: unexpected external host: ${match[1]}`);
  }
}

// Download sizes next to the download buttons, from the v0.12.0 release
// assets (gh release view v0.12.0 --json assets). Decimal units: below
// 1,000,000 bytes in whole KB, otherwise in MB to one decimal place.
const releaseAssetBytes = {
  "Windows ZIP": 661216, // LeanRows-v0.12.0-windows-x64-unsigned.zip
  "Linux .deb": 663460, // LeanRows-v0.12.0-linux-x86_64-preview.deb
  "Linux AppImage": 1726968, // LeanRows-v0.12.0-linux-x86_64-preview.AppImage
  "macOS ZIP": 1144962, // LeanRows-v0.12.0-macos-universal-preview.zip
};
function downloadSize(bytes) {
  return bytes < 1000000 ? `${Math.round(bytes / 1000)} KB` : `${(bytes / 1000000).toFixed(1)} MB`;
}
for (const [label, bytes] of Object.entries(releaseAssetBytes)) {
  const size = downloadSize(bytes);
  requireMatch(
    html,
    new RegExp(`<p class="download-size">[^<]*${label.replace(".", "\\.")}, ${size}[^<]*\\(v0\\.12\\.0\\)</p>`),
    `a download button must show the ${label} size: ${label}, ${size} (v0.12.0)`,
  );
}

// The macOS window capture: the macOS job of the v0.9.0 tag run
// (macos.yml run 47486534916, artifact leanrows-macos-capture), unchanged.
try {
  const capture = await readFile(resolve(siteRoot, "assets/leanrows-macos.png"));
  const expectedBytes = 171848;
  const expectedSha256 = "e270751766702304503a5647a76548920aeeb44f12fbc4b443de63041e50318e";
  if (capture.readUInt32BE(16) !== 1024 || capture.readUInt32BE(20) !== 768) {
    failures.push("assets/leanrows-macos.png must remain the 1024x768 runner capture");
  }
  if (capture.length !== expectedBytes) {
    failures.push(`assets/leanrows-macos.png must remain ${expectedBytes} bytes; found ${capture.length}`);
  }
  const sha256 = createHash("sha256").update(capture).digest("hex");
  if (sha256 !== expectedSha256) {
    failures.push(`assets/leanrows-macos.png SHA-256 must remain ${expectedSha256}; found ${sha256}`);
  }
} catch {
  // Reported above as a missing required file.
}
requireMatch(
  html,
  /<section class="section evidence-section" id="macos"[\s\S]*?src="assets\/leanrows-macos\.png"[\s\S]*?<\/section>/,
  "the macOS section must show the macOS capture",
);

// The "one row too many" sample. The page, scripts/make-one-row-too-many.mjs
// and this check share site/one-row-too-many/sample.mjs; regenerate the file
// here and hold the page to its line count, byte count and SHA-256.
const sampleHtml = subpages["one-row-too-many"] ?? "";
const expectedSample = {
  lines: 1048577,
  bytes: 30283718,
  sha256: "8cc1f3a8fb2fc9ca32a91265215ed6a0e8ab040120ba2f502645ff4928461c05",
};
try {
  const sample = await import(new URL("./one-row-too-many/sample.mjs", import.meta.url));
  const hash = createHash("sha256");
  let bytes = 0;
  let lines = 0;
  for (const text of sample.chunks()) {
    const data = Buffer.from(text, "ascii");
    if (data.toString("ascii") !== text) failures.push("the sample must be ASCII only");
    hash.update(data);
    bytes += data.length;
    for (const byte of data) if (byte === 0x0a) lines += 1;
  }
  const sha256 = hash.digest("hex");
  if (lines !== expectedSample.lines) failures.push(`the sample must have ${expectedSample.lines} lines; it has ${lines}`);
  if (bytes !== expectedSample.bytes) failures.push(`the sample must be ${expectedSample.bytes} bytes; it is ${bytes}`);
  if (sha256 !== expectedSample.sha256) {
    failures.push(`the sample SHA-256 must be ${expectedSample.sha256}; it is ${sha256}`);
  }
  if (sample.ROW_COUNT !== sample.EXCEL_ROW_LIMIT + 1 || sample.EXCEL_ROW_LIMIT !== 1048576) {
    failures.push("the sample must be exactly one row longer than Excel's 1,048,576-row worksheet");
  }
} catch (error) {
  failures.push(`the sample module could not be run: ${error.message}`);
}
requireMatch(
  sampleHtml,
  new RegExp(`<code id="expected-sha256">${expectedSample.sha256}</code>`),
  "the sample page must show the sample's SHA-256",
);
requireMatch(sampleHtml, /30,283,718 bytes/, "the sample page must give the sample's exact size");
requireMatch(sampleHtml, /1,048,577 lines/, "the sample page must give the sample's exact line count");
requireMatch(sampleHtml, /no header line/i, "the sample page must say the sample has no header line");
requireMatch(sampleHtml, /<script type="module" src="generate\.mjs"><\/script>/, "the sample page must load its generator");
requireMatch(sampleHtml, /node scripts\/make-one-row-too-many\.mjs/, "the sample page must give the command that reproduces the file");
requireMatch(sampleHtml, /15,841/, "the sample page must give the PHE figure from its source");
requireMatch(sampleHtml, /65,536/, "the sample page must give the .xls row limit");
requireMatch(
  sampleHtml,
  /href="https:\/\/www\.theregister\.com\/2020\/10\/05\/excel_england_coronavirus_contact_error\/"/,
  "the sample page must cite its source for the October 2020 case",
);
requireMatch(sampleHtml, /File not loaded completely/, "the sample page must quote Excel's older message");
requireMatch(sampleHtml, /This data set is too large for the Excel grid/, "the sample page must quote Excel's current message");
requireMatch(
  sampleHtml,
  /ready for input after 68 ms, at a peak working set of 16\.5 MiB/,
  "the sample page must quote the 0.9.0 release notes' measured Windows line",
);
for (const file of ["one-row-too-many/index.html", "one-row-too-many/sample.mjs", "one-row-too-many/generate.mjs"]) {
  const text = await readFile(resolve(siteRoot, file), "utf8").catch(() => "");
  if (file.endsWith("generate.mjs") && text === "") failures.push(`missing required site file: ${file}`);
  for (const call of ["fetch(", "XMLHttpRequest", "WebSocket", "sendBeacon", "EventSource", "import("]) {
    if (text.includes(call)) failures.push(`${file} must make no network request; found ${call}`);
  }
}

// The For IT page: the facts an administrator asks for, each traced in the PR
// that added it to the code or docs.
const itHtml = subpages["for-it"] ?? "";
for (const [pattern, message] of [
  [/<code>winget install abooodbah\.LeanRows<\/code>/, "the winget id"],
  [/9NMV8GKJXSN0/, "the Microsoft Store id"],
  [/LeanAppsStudio\.LeanRows/, "the Store package name"],
  [/CN=458105B3-C316-480B-BF11-629FB6061AE2/, "the Store package publisher"],
  [/gh attestation verify/, "the attestation check"],
  [/\.sha256/, "the checksum files"],
  [/HKCU\\Software\\LeanRows/, "the Windows settings key"],
  [/%LOCALAPPDATA%\\LeanRows/, "the Windows scratch folder"],
  [/api\.github\.com/, "the update check's only host"],
  [/off by default/, "that the update check is off by default"],
  [/install\.ps1 -ValidateOnly/, "the installer's validate-only mode"],
  [/uninstall\.ps1/, "the uninstaller"],
  [/~\/\.config\/leanrows\/settings\.ini/, "the Linux settings file"],
  [/~\/\.cache\/leanrows/, "the Linux scratch folder"],
  [/io\.github\.abooodbah\.LeanRows/, "the macOS settings domain"],
  [/~\/Library\/Caches\/LeanRows/, "the macOS scratch folder"],
  [/macOS app makes no network request/, "that the macOS app makes no network request"],
]) {
  requireMatch(itHtml, pattern, `the For IT page must give ${message}`);
}

// The README heading starts with the problem and names the three systems.
const readme = await readFile(resolve(siteRoot, "..", "README.md"), "utf8").catch(() => "");
requireMatch(
  readme,
  /^# LeanRows: open CSV files too big for Excel, on Windows, Linux and macOS\r?\n/,
  "README.md must start with the product name and the problem, and name Windows, Linux and macOS",
);
requireMatch(readme, /Linux 和 macOS/, "the README's Chinese section must name Linux and macOS");
requireMatch(readme, /Linux と macOS/, "the README's Japanese section must name Linux and macOS");
requireMatch(readme, /site\/assets\/leanrows-macos\.png/, "the README must show the macOS capture");

const primaryCount = (html.match(/class="primary-action"/g) ?? []).length;
if (primaryCount !== 1) {
  failures.push(`expected exactly one primary release action; found ${primaryCount}`);
}

const latestRelease = "https://github.com/abooodbah/leanrows/releases/latest";
if (!html.includes(`href="${latestRelease}"`)) {
  failures.push("the primary action must point to GitHub releases/latest");
}

for (const forbidden of ["TODO", "TBD", "lorem ipsum", "placeholder", "customer logo", "testimonial"]) {
  if (html.toLowerCase().includes(forbidden.toLowerCase())) {
    failures.push(`shipped copy contains forbidden placeholder phrase: ${forbidden}`);
  }
}

const ids = new Set([...html.matchAll(/\sid="([^"]+)"/g)].map((match) => match[1]));
for (const match of html.matchAll(/href="#([^"]+)"/g)) {
  if (!ids.has(match[1])) failures.push(`same-page link has no target: #${match[1]}`);
}

for (const match of html.matchAll(/(?:href|src)="([^"#]+)"/g)) {
  const value = match[1];
  if (/^(?:https?:|mailto:|data:)/i.test(value)) continue;
  let localPath = resolve(siteRoot, value.split(/[?#]/, 1)[0]);
  if (value.endsWith("/")) localPath = resolve(localPath, "index.html");
  if (!localPath.startsWith(siteRoot)) {
    failures.push(`local reference escapes site/: ${value}`);
    continue;
  }
  try {
    const entry = await stat(localPath);
    if (!entry.isFile()) failures.push(`local reference is not a file: ${value}`);
  } catch {
    failures.push(`missing local reference: ${value}`);
  }
}

const externalHosts = new Set(
  [...html.matchAll(/(?:href|src)="(https?:\/\/[^"/]+)/g)].map((match) => match[1]),
);
for (const host of externalHosts) {
  if (
    // A plain link to the Microsoft Store listing. The page loads nothing from it.
    host !== "https://apps.microsoft.com" &&
    // A plain link to the LeanRows video. The thumbnail is served from this site.
    host !== "https://www.youtube.com" &&
    host !== "https://github.com" &&
    // A plain link to the Chocolatey package page. The page loads nothing from it.
    host !== "https://community.chocolatey.org" &&
    host !== "https://abooodbah.github.io" &&
    // A plain link to the AlternativeTo listing. The badge image is served from this site.
    host !== "https://alternativeto.net" &&
    // A plain link to an article that lists LeanRows. The page loads nothing from it.
    host !== "https://python.plainenglish.io" &&
    // Plain links for the Android closed test: the testers group and the Play opt-in page.
    host !== "https://groups.google.com" &&
    host !== "https://play.google.com"
  ) {
    failures.push(`unexpected external host: ${host}`);
  }
}

// Since v0.9.0 LeanRows ships for Windows, Linux and macOS (previews); the page must not say Windows only.
requireMatch(html, /<title>LeanRows: free large CSV and log file viewer for Windows, Linux and macOS<\/title>/, "the page title must name Windows, Linux and macOS");
requireMatch(html, /<meta property="og:title" content="LeanRows: free large CSV and log file viewer for Windows, Linux and macOS">/, "og:title must name Windows, Linux and macOS");
requireMatch(html, /<span class="hero-line">Open huge CSV files on Windows, Linux and macOS<\/span>/, "the hero heading must name Windows, Linux and macOS");
if (/Windows x64 · Read only/.test(html)) failures.push("the eyebrow must not say Windows x64 only");
if (/A free, read-only Windows viewer/.test(html)) failures.push("the JSON-LD description must not say Windows only");
const taskPage = await readFile(resolve(siteRoot, "open-csv-too-large-for-excel/index.html"), "utf8");
if (/run on macOS or Linux/.test(taskPage)) failures.push("the task page must not say LeanRows does not run on macOS or Linux");
requireMatch(taskPage, /previews for Linux and macOS/, "the task page must say Linux and macOS previews exist");

if (failures.length > 0) {
  console.error("LeanRows site validation failed:");
  for (const failure of failures) console.error(`- ${failure}`);
  process.exitCode = 1;
} else {
  console.log("LeanRows site validation passed (semantic, link, asset, and responsive contracts)." );
}
