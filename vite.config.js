// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
import adapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";
import { createViteLicensePlugin } from "rollup-license-plugin";
import { readFileSync } from "node:fs";
import { readdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { changelogModule } from "./scripts/vite-changelog.mjs";

/**
 * Reads the `accepted = [ ... ]` array from src-tauri/about.toml.
 * Plain regex on purpose (no TOML parser dependency): comments are stripped,
 * then each double-quoted string inside the array is an SPDX id. Throws when the
 * array is missing or empty so the guard can never silently allow everything.
 * @param {URL} aboutTomlUrl
 * @returns {Set<string>}
 */
function loadAcceptedLicenses(aboutTomlUrl) {
  const path = fileURLToPath(aboutTomlUrl);
  const uncommented = readFileSync(path, "utf8").replace(/#.*$/gm, "");
  const match = uncommented.match(/^\s*accepted\s*=\s*\[([^\]]*)\]/m);
  if (!match) {
    throw new Error(`License guard: no "accepted = [...]" array found in ${path}`);
  }
  const ids = [...match[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  if (ids.length === 0) {
    throw new Error(`License guard: "accepted" array in ${path} is empty`);
  }
  return new Set(ids);
}

// Frontend COPYLEFT GUARD. The list comes from src-tauri/about.toml, which is the
// single source of truth (cargo-about reads the same file for the Rust side).
// Never add GPL/AGPL/LGPL/SSPL there - a copyleft package must break the build,
// not ship silently.
const ACCEPTED_LICENSES = loadAcceptedLicenses(
  new URL("./src-tauri/about.toml", import.meta.url),
);

/**
 * True when an SPDX expression can be satisfied using ACCEPTED_LICENSES.
 * `A OR B` needs one side, `A AND B` needs both, `A WITH X` is judged by `A`.
 * Malformed expressions return false so they fail closed.
 * @param {string} expression
 * @returns {boolean}
 */
function isAcceptableLicense(expression) {
  const tokens = expression.match(/\(|\)|[^\s()]+/g) ?? [];
  let pos = 0;
  const take = () => tokens[pos++];
  const peek = () => tokens[pos];

  const parseAtom = () => {
    const token = take();
    if (token === "(") {
      const value = parseOr();
      if (take() !== ")") throw new Error("unclosed parenthesis");
      return value;
    }
    if (token === undefined || [")", "AND", "OR", "WITH"].includes(token)) {
      throw new Error("unexpected token");
    }
    const allowed = ACCEPTED_LICENSES.has(token);
    if (peek() === "WITH") {
      take();
      if (take() === undefined) throw new Error("missing exception id");
    }
    return allowed;
  };
  const parseAnd = () => {
    let value = parseAtom();
    while (peek() === "AND") {
      take();
      const rhs = parseAtom();
      value = value && rhs;
    }
    return value;
  };
  function parseOr() {
    let value = parseAnd();
    while (peek() === "OR") {
      take();
      const rhs = parseAnd();
      value = value || rhs;
    }
    return value;
  }

  try {
    const result = parseOr();
    return pos === tokens.length && result;
  } catch {
    return false;
  }
}

// Packages that ship a LICENSE file but omit the `license` field in package.json
// (the plugin can't infer SPDX from text alone). Verified by reading each
// package's bundled LICENSE file. Shared by the guard and the attribution plugin.
const licenseOverrides = {
  // MIT - node_modules/svelte-toolbelt/LICENSE (Hunter Johnston, Thomas G. Lopes)
  "svelte-toolbelt@0.10.6": "MIT",
};

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;
// Single source of truth for the dev port; scripts/env/load.mjs validates it and passes
// the same value to Tauri. HMR takes the next port up. Default matches tauri.conf.json5.
// @ts-expect-error process is a nodejs global
const devPort = Number(process.env.DEV_PORT) || 8420;
const hmrPort = devPort + 1;

// https://vitejs.dev/config/
/**
 * Pick a package's license file deterministically: the alphabetically first file
 * named LICENSE* / LICENCE*. rollup-license-plugin takes the first match in
 * readdir() order, which depends on the filesystem and install, so a dual-licensed
 * package shipping both LICENSE_APACHE-2.0 and LICENSE_MIT (eg @tauri-apps/api)
 * flipped its notice text between CI runs and failed "Attribution is current".
 * See KNOWN_ISSUES.md.
 * @param {string} moduleDir
 * @returns {Promise<string | undefined>}
 */
async function pickLicenseFile(moduleDir) {
  const entries = await readdir(moduleDir, { withFileTypes: true });
  return entries
    .filter((entry) => !entry.isDirectory() && /^licen[cs]e/i.test(entry.name))
    .map((entry) => entry.name)
    .sort()[0];
}

export default defineConfig(async () => ({
  plugins: [
    changelogModule(),
    tailwindcss(),
    // SvelteKit 3 config (formerly svelte.config.js). Tauri has no Node server
    // for SSR, so adapter-static prerenders the app (SSG):
    // https://v2.tauri.app/start/frontend/sveltekit/
    sveltekit({
      // Routes <style> blocks through PostCSS (lang="postcss" styles).
      preprocess: vitePreprocess(),
      adapter: adapter({
        pages: "static",
        assets: "static",
        fallback: "index.html",
      }),
    }),
    // Copyleft guard: runs on every production build (apply: "build", so never in
    // dev). Fails the build naming the package if any npm package bundled into the
    // webview has a license outside ACCEPTED_LICENSES. Mirrors src-tauri/about.toml.
    // Only bundled modules are checked (dev-only deps such as sharp never reach
    // renderChunk). No output file is emitted; the guard is a check only.
    createViteLicensePlugin({
      outputFilename: false,
      licenseOverrides,
      unacceptableLicenseTest: (license) => !isAcceptableLicense(license),
    }),
    // Emit a manifest of the third-party npm packages Vite actually bundles into
    // the shipped webview (name, version, SPDX license, license text), consumed by
    // `scripts/gen-attribution.mjs` to build the /attribution page data.
    //
    // GATED behind GEN_ATTRIBUTION=1 (set only by gen-attribution.mjs) so it never
    // runs during normal dev or the release `tauri build`: it reads license texts
    // and replenishes missing ones from spdx.org, which must stay an explicit,
    // separate step. The copyleft guard above is always on.
    // @ts-expect-error process is a nodejs global
    ...(process.env.GEN_ATTRIBUTION === "1"
      ? [
          createViteLicensePlugin({
            outputFilename: "oss-licenses.json",
            // Fall back to canonical SPDX license text when a package ships none.
            replenishDefaultLicenseTexts: true,
            licenseOverrides,
            // Deterministic license file pick (see pickLicenseFile). The plugin only
            // exposes this through its typed test hook.
            __mocks__: { getLicenseFileName: pickLicenseFile },
          }),
        ]
      : []),
  ],

  // Suppress source maps for Vite's pre-bundled node_modules deps.
  //
  // Without this, each bundled dep (node_modules/.vite/deps/*.js) emits a
  // `//# sourceMappingURL=X.js.map` comment, and the Tauri webview tries to
  // eagerly fetch the sidecar .js.map. Those fetches 404 with "Connection
  // refused" under WSL dev (72+ red errors in DevTools console on app start).
  //
  // This only disables source maps for PRE-BUNDLED third-party deps. Our own
  // app code (Svelte components, TypeScript, stores) still gets full source
  // maps for debugging.
  optimizeDeps: {
    // Vite 8 pre-bundles deps with Rolldown (esbuildOptions is deprecated).
    rolldownOptions: {
      output: {
        sourcemap: false,
      },
    },
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: devPort,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: hmrPort,
        }
      : {
          protocol: "ws",
          port: hmrPort,
          timeout: 30000,
          overlay: true,
          // Keep trying to reconnect
          clientPort: hmrPort,
        },
    watch: {
      // 3. tell vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
