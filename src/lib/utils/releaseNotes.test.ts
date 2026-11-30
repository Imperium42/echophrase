// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, expect, it } from 'vitest';
import { hasDevNotes, stripDevNotes } from './releaseNotes';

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
