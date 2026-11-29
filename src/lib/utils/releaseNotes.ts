// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Release notes come from CHANGELOG.md. Contributor-facing entries live under a
 * `### Developers` heading inside each version and are hidden in the update
 * modal unless the user ticks "Show developer changes".
 */

const DEV_HEADING = /^###\s+Developers\s*$/i;
const ANY_HEADING = /^#{1,3}\s/;

/** True when the notes contain at least one `### Developers` section. */
export function hasDevNotes(md: string): boolean {
  return md.split('\n').some(line => DEV_HEADING.test(line.trim()));
}

/** Drop every `### Developers` section (up to the next heading). */
export function stripDevNotes(md: string): string {
  const out: string[] = [];
  let skipping = false;
  for (const line of md.split('\n')) {
    const trimmed = line.trim();
    if (DEV_HEADING.test(trimmed)) {
      skipping = true;
      continue;
    }
    if (skipping && ANY_HEADING.test(trimmed)) skipping = false;
    if (!skipping) out.push(line);
  }
  return out
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}
