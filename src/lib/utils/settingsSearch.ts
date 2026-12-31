// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Settings search keywords.
 *
 * A query matches a section if it is a substring of the section's localized title, of the
 * name of any setting in it, or of any extra keyword. Names and keywords count from ANY
 * locale, so English terms ("gpu", "history") work in a Chinese UI and Simplified terms
 * work in a Traditional UI. Names are read from the section's own texts (see
 * SECTION_TEXTS); keywords add other words people type, and live in the locale files under
 * `settingsSearch.<sectionKey>` as one comma-separated string.
 * Substring matching needs no word boundaries, so it works for CJK too.
 */
import en from '#lib/locales/en.json';
import zhTW from '#lib/locales/zh-TW.json';
import zhCN from '#lib/locales/zh-CN.json';

type KeywordTable = Record<string, string>;

/** Split a comma-separated keyword string into trimmed, lowercased terms. */
export function parseTerms(csv: string | undefined): string[] {
  if (!csv) return [];
  return csv
    .split(',')
    .map(term => term.trim().toLowerCase())
    .filter(Boolean);
}

/** Which locale blocks hold a section's texts, when it is not one called like the section. */
const SECTION_TEXTS: Record<string, string[]> = {
  language: ['languageSettings'],
  model: ['modelSettings'],
  // Its block is almost all texts of the import window, not of Settings.
  customModel: [],
  transform: ['transformModel'],
  output: ['outputSettings', 'outputModes'],
  audio: ['audioInput'],
  recording: ['recordingSettings'],
};

/** Texts that explain a setting or report on it, rather than name it. */
const NOT_A_NAME = /(hint|tooltip|aria|desc|note|caution|warning|error|failed|placeholder)/i;
const MAX_NAME_LENGTH = 50;

type LocaleTexts = Record<string, unknown> & { settingsSearch: KeywordTable };

/** The names of the settings in `section`, lowercased. */
export function settingNames(locale: LocaleTexts, section: string): string[] {
  return (SECTION_TEXTS[section] ?? [section])
    .flatMap(block => Object.entries(locale[block] ?? {}))
    .filter(([key]) => !NOT_A_NAME.test(key))
    .map(([, text]) => text)
    .filter((text): text is string => typeof text === 'string')
    .filter(text => text.length <= MAX_NAME_LENGTH && !text.includes('{'))
    .map(text => text.toLowerCase());
}

const SEARCH_INDEX: Record<string, string[]> = {};
for (const locale of [en, zhTW, zhCN] as LocaleTexts[]) {
  for (const [section, csv] of Object.entries(locale.settingsSearch)) {
    SEARCH_INDEX[section] = [
      ...(SEARCH_INDEX[section] ?? []),
      ...parseTerms(csv),
      ...settingNames(locale, section),
    ];
  }
}

/** True when `query` is empty or matches the section's title, setting names or keywords. */
export function matchesSettingsSection(
  query: string,
  sectionKey: string,
  sectionTitle: string
): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  if (sectionTitle.toLowerCase().includes(q)) return true;
  return (SEARCH_INDEX[sectionKey] ?? []).some(term => term.includes(q));
}
