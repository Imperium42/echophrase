// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import { describe, expect, it } from 'vitest';

// By URL: the script is outside the TypeScript project, which refuses a plain import.
const script = pathToFileURL('scripts/check-changelog.mjs').href;
const { changelogProblems } = (await import(/* @vite-ignore */ script)) as {
  changelogProblems: (text: string, release?: string) => string[];
};

const NEW = '## [v1.1.0] - 2027-01-02\n<!-- discord: new thing -->\n\n### Added\n- A thing.\n\n';
const OLD = '## [v1.0.0] - 2027-01-01\n\n### Fixed\n- A bug.\n';
const problems = (body: string, release?: string): string[] =>
  changelogProblems(`# Changelog\n\n${body}`, release);

describe('changelogProblems', () => {
  it('accepts a good changelog, and the real one', () => {
    expect(problems(NEW + OLD, '1.1.0')).toEqual([]);
    expect(problems(`## [Unreleased]\n\n### Added\n- More.\n\n${NEW}${OLD}`)).toEqual([]);
    expect(changelogProblems(readFileSync('CHANGELOG.md', 'utf-8'))).toEqual([]);
  });

  it('refuses a release with [Unreleased] left in, filled or empty', () => {
    for (const body of ['', '### Added\n- More.\n\n']) {
      const found = problems(`## [Unreleased]\n\n${body}${NEW}${OLD}`, '1.1.0').join('\n');
      expect(found).toContain('[Unreleased] is still there');
    }
    expect(problems(`## [Unreleased]\n\n${NEW}`).join()).toContain('[Unreleased] is empty');
  });

  it.each([
    ['notes for another version', NEW + OLD, '1.2.0', 'expected [v1.2.0]'],
    ['no Discord line', OLD, '1.0.0', 'discord'],
    ['only developer notes', NEW.replace('Added', 'Developers'), '1.1.0', 'nothing for users'],
    ['a heading without entries', NEW.replace('- A thing.', ''), undefined, 'has no entries'],
    ['placeholder text', NEW.replace('A thing.', 'TBD'), undefined, 'placeholder'],
    ['versions out of order', OLD + NEW, undefined, 'is not older than'],
    ['an unreadable heading', NEW.replace('v1.1.0', '1.1.0'), undefined, 'unreadable'],
    ['a dash we do not use', NEW.replace('A thing', 'A \u2013 thing'), undefined, 'plain hyphen'],
  ])('refuses %s', (_name, body, release, message) => {
    expect(problems(body, release).join('\n')).toContain(message);
  });
});
