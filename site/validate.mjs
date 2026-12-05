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
  /LeanRows v0.9.0 keeps the virtual owner-data grid/i,
  "the current interface description must identify v0.9.0 and its owner-data grid",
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
    if (structuredData.name !== "LeanRows" || structuredData.softwareVersion !== "0.9.0") {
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

// The task page is plain HTML beside index.html; check its own basics and local references.
const taskDir = resolve(siteRoot, "open-csv-too-large-for-excel");
const taskHtml = await readFile(resolve(taskDir, "index.html"), "utf8").catch(() => "");
requireMatch(taskHtml, /^<!doctype html>/i, "the task page must start with an HTML5 doctype");
requireMatch(
  taskHtml,
  /<link rel="canonical" href="https:\/\/abooodbah\.github\.io\/leanrows\/open-csv-too-large-for-excel\/">/,
  "the task page must declare its canonical URL",
);
requireMatch(taskHtml, /<meta\s+name="description"/i, "the task page needs a meta description");
if ((taskHtml.match(/<h1\b/gi) ?? []).length !== 1) failures.push("the task page must have exactly one h1");
for (const match of taskHtml.matchAll(/(?:href|src)="([^"#]+)"/g)) {
  const value = match[1];
  if (/^(?:https?:|mailto:|data:)/i.test(value)) continue;
  let localPath = resolve(taskDir, value.split(/[?#]/, 1)[0]);
  if (value.endsWith("/")) localPath = resolve(localPath, "index.html");
  if (!localPath.startsWith(siteRoot)) {
    failures.push(`task page reference escapes site/: ${value}`);
    continue;
  }
  try {
    const entry = await stat(localPath);
    if (!entry.isFile()) failures.push(`task page reference is not a file: ${value}`);
  } catch {
    failures.push(`task page has a missing local reference: ${value}`);
  }
}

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
    host !== "https://github.com" &&
    // A plain link to the Chocolatey package page. The page loads nothing from it.
    host !== "https://community.chocolatey.org" &&
    host !== "https://abooodbah.github.io" &&
    // A plain link to the AlternativeTo listing. The badge image is served from this site.
    host !== "https://alternativeto.net" &&
    // Plain links for the Android closed test: the testers group and the Play opt-in page.
    host !== "https://groups.google.com" &&
    host !== "https://play.google.com"
  ) {
    failures.push(`unexpected external host: ${host}`);
  }
}

if (failures.length > 0) {
  console.error("LeanRows site validation failed:");
  for (const failure of failures) console.error(`- ${failure}`);
  process.exitCode = 1;
} else {
  console.log("LeanRows site validation passed (semantic, link, asset, and responsive contracts)." );
}
