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

/**
 * Minimal markdown -> HTML for release notes (headers, bullets, bold, code).
 * Blank lines around headings and lists are dropped, so the spacing between
 * blocks comes from CSS margins alone; blank lines inside plain text stay.
 */
export function renderReleaseNotes(md: string): string {
  return (
    md
      // Escape HTML first
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      // Headers
      .replace(/^### (.+)$/gm, '<h3>$1</h3>')
      .replace(/^## (.+)$/gm, '<h2>$1</h2>')
      .replace(/^# (.+)$/gm, '<h1>$1</h1>')
      // Bold
      .replace(/\*\*(.+?)\*\*/g, '<strong>$1</strong>')
      // Inline code
      .replace(/`(.+?)`/g, '<code>$1</code>')
      // Bullet lists
      .replace(/^[-*] (.+)$/gm, '<li>$1</li>')
      // Wrap consecutive <li> in <ul>
      .replace(/(<li>[\s\S]*?<\/li>)(\n(?!<li>)|$)/g, (_m, list) => `<ul>${list}</ul>`)
      // Newlines next to a block element add no space of their own
      .replace(/\n+(?=<(?:h[1-3]|ul)>)/g, '')
      .replace(/(<\/h[1-3]>|<\/ul>)\n+/g, '$1')
      // Remaining newlines are line breaks in plain text
      .replace(/\n(?!<li>)/g, '<br>')
  );
}

/**
 * The body of one version's section in CHANGELOG.md (`## [vX.Y.Z] ...` or
 * `## [Unreleased]`), without its heading or HTML comments. Empty when the
 * section is missing.
 */
export function changelogSection(changelog: string, version: string): string {
  const want = version.replace(/^v/i, '').toLowerCase();
  const lines = changelog.split('\n');
  const isWanted = (line: string) => {
    const m = /^##\s+\[v?([^\]]+)\]/i.exec(line.trim());
    return m !== null && m[1].toLowerCase() === want;
  };
  const start = lines.findIndex(isWanted);
  if (start < 0) return '';
  const rest = lines.slice(start + 1);
  const end = rest.findIndex(line => /^##\s/.test(line.trim()));
  return (end < 0 ? rest : rest.slice(0, end))
    .join('\n')
    .replace(/<!--[\s\S]*?-->/g, '')
    .trim();
}
