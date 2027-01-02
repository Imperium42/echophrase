// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

// Checks CHANGELOG.md, which users read in the update window, in the "What's
// new" popup and on the release page.
//
//   bun scripts/check-changelog.mjs             every PR (ci.yml)
//   bun scripts/check-changelog.mjs --release   before tagging, and release.yml
//                                               before it drafts or builds
//
// --release also wants the notes of the version being released: on top, filled,
// with a Discord line, and no [Unreleased] heading left (v1.6.0 shipped one).
// And a picture or clip of that version, and only of that one, for the popup.

import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath, pathToFileURL } from 'node:url';

const TYPES = ['Added', 'Changed', 'Improved', 'Fixed', 'Removed', 'Security', 'Developers'];
const VERSION = /^## \[v(\d+)\.(\d+)\.(\d+)(?:-beta\.(\d+))?\] - (\d{4}-\d{2}-\d{2})$/;
const PLACEHOLDER = /\b(TBD|TODO|WIP|FIXME)\b|^- *$|see echophrase\.com for details/i;

/** Negative when `a` is older than `b`. A beta is older than its release. */
function compare(a, b) {
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return a[i] - b[i];
  return 0;
}

/**
 * The problems in a changelog, one line each. `release` is the version being
 * released (`1.7.0`), or undefined for an ordinary check.
 */
export function changelogProblems(text, release) {
  const problems = [];
  const sections = [];
  // The first entry (2025-12) has its own layout: a list of everything in the app.
  text = text.split(/^## \[0\.8\.0-beta\]/m)[0];
  text.split(/\r?\n/).forEach((line, index) => {
    const at = `line ${index + 1}`;
    const section = sections.at(-1);
    if (/[\u2013\u2014]/.test(line))
      problems.push(`${at}: use a plain hyphen, not an en or em dash`);
    if (/^##(?!#)/.test(line)) {
      const match = VERSION.exec(line);
      const unreleased = line === '## [Unreleased]';
      if (!match && !unreleased) problems.push(`${at}: unreadable version heading "${line}"`);
      sections.push({
        name: unreleased ? '[Unreleased]' : line.slice(3).split(' - ')[0],
        at,
        unreleased,
        version: match && [+match[1], +match[2], +match[3], match[4] ? +match[4] : Infinity],
        date: match?.[5],
        discord: false,
        types: [],
      });
    } else if (!section) {
      if (/^(###|- )/.test(line)) problems.push(`${at}: text above the first version heading`);
    } else if (line.startsWith('### ')) {
      const type = line.slice(4);
      if (!TYPES.includes(type)) problems.push(`${at}: unknown heading "${line}"`);
      if (section.types.some(other => other.type === type)) {
        problems.push(`${at}: ${section.name} has "${line}" twice`);
      }
      section.types.push({ type, at, bullets: 0 });
    } else if (/^<!-- discord: \S.* -->$/.test(line)) {
      section.discord = true;
    } else if (line.startsWith('-')) {
      if (PLACEHOLDER.test(line)) problems.push(`${at}: placeholder text "${line}"`);
      if (section.types.length) section.types.at(-1).bullets++;
    }
  });

  sections.forEach((section, index) => {
    if (section.unreleased && index > 0) {
      problems.push(`${section.at}: [Unreleased] must be the first section, and only once`);
    }
    if (!section.types.length) problems.push(`${section.at}: ${section.name} is empty`);
    for (const { type, at, bullets } of section.types) {
      if (!bullets) problems.push(`${at}: "### ${type}" in ${section.name} has no entries`);
    }
    const older = sections[index + 1];
    if (section.version && older?.version) {
      if (compare(section.version, older.version) <= 0) {
        problems.push(`${older.at}: ${older.name} is not older than ${section.name} above it`);
      }
      if (section.date < older.date) {
        problems.push(`${section.at}: ${section.name} is dated before ${older.name}`);
      }
    }
  });

  if (release) {
    const unreleased = sections.find(section => section.unreleased);
    if (unreleased) {
      problems.push(`${unreleased.at}: [Unreleased] is still there, rename it to v${release}`);
    }
    const top = sections.find(section => !section.unreleased);
    if (top?.name !== `[v${release}]`) {
      problems.push(`the newest version is ${top?.name ?? 'missing'}, expected [v${release}]`);
    } else {
      if (!top.discord) problems.push(`${top.at}: ${top.name} has no "<!-- discord: ... -->" line`);
      if (!top.types.some(({ type }) => type !== 'Developers')) {
        problems.push(`${top.at}: ${top.name} has nothing for users, only "### Developers"`);
      }
    }
  }
  return problems;
}

/** The version, when the three files that hold it and the tag agree. */
function releaseVersion(read, tag) {
  const versions = {
    'package.json': /"version":\s*"([^"]+)"/.exec(read('package.json'))?.[1],
    'src-tauri/tauri.conf.json5': /"version":\s*"([^"]+)"/.exec(
      read('src-tauri/tauri.conf.json5')
    )?.[1],
    'src-tauri/Cargo.toml': /^version = "([^"]+)"/m.exec(read('src-tauri/Cargo.toml'))?.[1],
  };
  if (tag) versions['the tag'] = tag.replace(/^v/, '');
  const agree = new Set(Object.values(versions)).size === 1;
  return {
    version: versions['package.json'],
    problems: agree
      ? []
      : [
          `versions differ: ${Object.entries(versions)
            .map(entry => entry.join(' '))
            .join(', ')}`,
        ],
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const read = path => readFileSync(fileURLToPath(new URL(`../${path}`, import.meta.url)), 'utf-8');
  const tag = process.env.GITHUB_REF_TYPE === 'tag' ? process.env.GITHUB_REF_NAME : undefined;
  const release = process.argv.includes('--release') ? releaseVersion(read, tag) : undefined;
  const problems = [
    ...(release?.problems ?? []),
    ...changelogProblems(read('CHANGELOG.md'), release?.version),
  ];
  if (release) {
    const media = readdirSync(fileURLToPath(new URL('../static/whats-new', import.meta.url)));
    const current = [`v${release.version}.png`, `v${release.version}.webm`];
    for (const file of media.filter(name => !current.includes(name) && !name.startsWith('.'))) {
      problems.push(`static/whats-new/${file} is of another version: replace it`);
    }
    if (!media.some(name => current.includes(name))) {
      problems.push(`static/whats-new has no ${current.join(' or ')} for the "What's new" popup`);
    }
  }
  for (const problem of problems) {
    console.error(`${process.env.GITHUB_ACTIONS ? '::error file=CHANGELOG.md::' : ''}${problem}`);
  }
  if (problems.length) process.exit(1);
  console.log(`CHANGELOG.md is ready${release ? ` for v${release.version}` : ''}`);
}
