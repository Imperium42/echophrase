// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, expect, it } from 'vitest';
import {
  bareLanguageCode,
  languageLabel,
  languageList,
  languageName,
  nativeLanguageName,
  sortByLanguageName,
} from './languageNames';
import { MODEL_REGISTRY } from '#lib/types/models.ts';

describe('language names', () => {
  it('names a language in the UI language and in its own', () => {
    expect(languageName('ja', 'en')).toBe('Japanese');
    expect(nativeLanguageName('ja')).toBe('日本語');
    expect(languageLabel('ja', 'en')).toBe('Japanese (日本語)');
    expect(languageName('en', 'zh-TW')).toBe('英文');
  });

  it('shows one name when both are the same', () => {
    expect(languageLabel('en', 'en')).toBe('English');
    expect(languageLabel('zh', 'zh-TW')).toBe('中文');
  });

  it('starts a native name with a capital', () => {
    expect(languageLabel('fr', 'en')).toBe('French (Français)');
  });

  it('gives the code back for one it cannot name', () => {
    expect(languageName('not a code', 'en')).toBe('not a code');
    expect(languageLabel('qqq', 'en')).toBe('qqq');
  });

  it('has a real name for every language a model lists', () => {
    const codes = new Set(MODEL_REGISTRY.flatMap(model => model.languageCodes ?? []));
    expect(codes.size).toBeGreaterThan(30);
    for (const code of codes) {
      for (const locale of ['en', 'zh-TW', 'zh-CN']) {
        expect(languageName(code, locale), `${code} in ${locale}`).not.toBe(code);
      }
    }
  });

  it('reduces a code to its language', () => {
    expect(bareLanguageCode('zh-TW')).toBe('zh');
    expect(bareLanguageCode(' JA_jp ')).toBe('ja');
    expect(bareLanguageCode('yue')).toBe('yue');
  });

  it('sorts by the name, not the code', () => {
    // German, Spanish, Japanese.
    expect(sortByLanguageName(['ja', 'es', 'de'], 'en')).toEqual(['de', 'ja', 'es']);
  });

  it('joins names the way the UI language does', () => {
    expect(languageList(['en', 'ja'], 'en')).toBe('English and Japanese');
    expect(languageList(['en'], 'en')).toBe('English');
  });
});
