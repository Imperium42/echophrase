// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, expect, it } from 'vitest';
import { changelogSection, hasDevNotes, renderReleaseNotes, stripDevNotes } from './releaseNotes';

const NOTES = `## [v1.2.0] - 2026-12-01

### Added
- Overlay.

### Developers
- Faster Rust tests.

## [v1.1.0] - 2026-11-26

### Fixed
- A bug.

### Developers
- CI tweak.`;

describe('releaseNotes', () => {
  it('detects developer sections', () => {
    expect(hasDevNotes(NOTES)).toBe(true);
    expect(hasDevNotes('### Added\n- x')).toBe(false);
  });

  it('strips every developer section and keeps the rest', () => {
    const out = stripDevNotes(NOTES);
    expect(out).not.toContain('Developers');
    expect(out).not.toContain('Faster Rust tests');
    expect(out).not.toContain('CI tweak');
    expect(out).toContain('- Overlay.');
    expect(out).toContain('## [v1.1.0] - 2026-11-26');
    expect(out).toContain('- A bug.');
  });

  it('leaves notes without a developer section unchanged', () => {
    const md = '### Added\n- x';
    expect(stripDevNotes(md)).toBe(md);
  });
});

describe('renderReleaseNotes', () => {
  const TWO_VERSIONS = `## [v1.3.3] - 2026-12-05

### Fixed
- One.
- Two.

## [v1.3.2] - 2026-12-04

### Fixed
- Three.`;

  it('adds no line breaks around headings and lists', () => {
    expect(renderReleaseNotes(TWO_VERSIONS)).toBe(
      '<h2>[v1.3.3] - 2026-12-05</h2><h3>Fixed</h3><ul><li>One.</li>\n<li>Two.</li></ul>' +
        '<h2>[v1.3.2] - 2026-12-04</h2><h3>Fixed</h3><ul><li>Three.</li></ul>'
    );
  });

  it('keeps line breaks inside plain text', () => {
    expect(renderReleaseNotes('First line.\n\nSecond line.\n- Item')).toBe(
      'First line.<br><br>Second line.<ul><li>Item</li></ul>'
    );
  });

  it('escapes HTML and renders bold and code', () => {
    expect(renderReleaseNotes('- **Bold** `<b>`')).toBe(
      '<ul><li><strong>Bold</strong> <code>&lt;b&gt;</code></li></ul>'
    );
  });
});

describe('changelogSection', () => {
  const log = [
    '# Changelog',
    '',
    '## [Unreleased]',
    '',
    '### Added',
    '- New thing',
    '',
    '## [v1.3.3] - 2026-12-05',
    '<!-- discord: hidden -->',
    '### Fixed',
    '- Old fix',
  ].join('\n');

  it('returns one version without its heading or comments', () => {
    expect(changelogSection(log, '1.3.3')).toBe('### Fixed\n- Old fix');
    expect(changelogSection(log, 'v1.3.3')).toBe('### Fixed\n- Old fix');
  });

  it('stops at the next version and finds Unreleased', () => {
    expect(changelogSection(log, 'unreleased')).toBe('### Added\n- New thing');
  });

  it('is empty for a missing version', () => {
    expect(changelogSection(log, '9.9.9')).toBe('');
  });
});
