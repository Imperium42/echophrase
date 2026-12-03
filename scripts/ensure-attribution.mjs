#!/usr/bin/env node

// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

// Pre-commit guard for the "Attribution is current" CI job. Run from repo root
// (husky does): `bun scripts/ensure-attribution.mjs`.
//
// When the commit stages a file the third-party notices are generated from, this
// regenerates them (scripts/gen-attribution.mjs) and stages the result, so a
// dependency change and its attribution always land in the same commit. Any other
// commit exits immediately.
//
// The job failed on five PRs before this existed, every time because a lockfile
// change was committed without `bun run licenses:generate`.
//
//   --force                  regenerate even when no input is staged
//   SKIP_ATTRIBUTION=1       skip (CI will still fail a stale commit)

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

/** Files whose content decides what gen-attribution.mjs writes. */
const INPUTS = [
  "Cargo.lock",
  "bun.lock",
  "src-tauri/about.toml",
  "src-tauri/about.hbs",
  "scripts/gen-attribution.mjs",
  "vite.config.js", // npm license plugin config and overrides
];

/** The committed generator outputs that CI diffs. */
const OUTPUTS = ["ATTRIBUTION.md", "src-tauri/licenses/THIRD-PARTY-NOTICES.txt"];

/** `vite build` rewrites this tracked file; it is not an attribution output. */
const BUILD_CHURN = "static/index.html";

function git(args) {
  return execFileSync("git", args, { cwd: repoRoot, encoding: "utf8" });
}

function fail(message) {
  console.error(`[attribution] ${message}`);
  console.error(
    "[attribution] To commit anyway, set SKIP_ATTRIBUTION=1 (the CI job will fail until the notices are regenerated).",
  );
  process.exit(1);
}

/** The cargo-about version CI pins; ci.yml is the single source of truth. */
function pinnedCargoAbout() {
  const ci = readFileSync(resolve(repoRoot, ".github/workflows/ci.yml"), "utf8");
  const match = ci.match(/tool:\s*cargo-about@(\d+\.\d+\.\d+)/);
  if (!match) fail("could not read the pinned cargo-about version from .github/workflows/ci.yml");
  return match[1];
}

function installedCargoAbout() {
  try {
    const out = execFileSync("cargo", ["about", "--version"], { cwd: repoRoot, encoding: "utf8" });
    return out.match(/(\d+\.\d+\.\d+)/)?.[1] ?? null;
  } catch {
    return null;
  }
}

function main() {
  if (process.env.SKIP_ATTRIBUTION === "1") {
    console.log("[attribution] SKIP_ATTRIBUTION=1 - not checking");
    return;
  }

  const staged = git(["diff", "--cached", "--name-only"]).split("\n").filter(Boolean);
  const touched = INPUTS.filter((file) => staged.includes(file));
  if (touched.length === 0 && !process.argv.includes("--force")) return;

  console.log(
    `[attribution] ${touched.length ? `${touched.join(", ")} staged` : "--force"} - regenerating third-party notices...`,
  );

  // A different cargo-about version groups notices differently, so its output
  // would fail CI just the same as a stale file.
  const pinned = pinnedCargoAbout();
  const installed = installedCargoAbout();
  if (installed !== pinned) {
    fail(
      `cargo-about ${pinned} is required (found: ${installed ?? "none"}). ` +
        `Install it with: cargo install cargo-about@${pinned} --locked --features cli`,
    );
  }

  const churnWasClean = git(["status", "--porcelain", "--", BUILD_CHURN]).trim() === "";

  let generated = true;
  try {
    execFileSync("bun", ["scripts/gen-attribution.mjs"], { cwd: repoRoot, stdio: "inherit" });
  } catch {
    generated = false;
  }
  // Restore before failing: fail() exits the process, which would skip a `finally`.
  if (churnWasClean) git(["checkout", "--", BUILD_CHURN]);
  if (!generated) {
    fail("scripts/gen-attribution.mjs failed (see the output above); nothing was staged");
  }

  const changed = git(["status", "--porcelain", "--", ...OUTPUTS]).trim();
  git(["add", "--", ...OUTPUTS]);
  console.log(
    changed
      ? "[attribution] notices changed and were added to this commit"
      : "[attribution] notices already current",
  );
}

main();
