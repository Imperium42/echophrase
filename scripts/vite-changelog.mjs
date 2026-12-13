// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

// Vite plugin shared by vite.config.js and vitest.config.js.

import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

/**
 * `virtual:changelog` exports CHANGELOG.md as a string, for the post-update
 * "What's new" popup. A `?raw` import of it doesn't work in dev: the dev
 * server hands root files back as text/markdown instead of a module.
 */
export function changelogModule() {
  const id = 'virtual:changelog';
  const resolved = '\0' + id;
  const file = fileURLToPath(new URL('../CHANGELOG.md', import.meta.url));
  return {
    name: 'echophrase-changelog',
    resolveId: source => (source === id ? resolved : null),
    load(loadId) {
      if (loadId !== resolved) return null;
      this.addWatchFile(file);
      return `export default ${JSON.stringify(readFileSync(file, 'utf-8'))};`;
    },
  };
}
