// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/** CHANGELOG.md as a string (vite.config.js `changelogModule`). */
declare module 'virtual:changelog' {
  const changelog: string;
  export default changelog;
}
