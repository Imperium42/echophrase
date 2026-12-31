// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, expect, it } from 'vitest';
import en from '#lib/locales/en.json';
import { MODEL_REGISTRY } from '#lib/types/models.ts';
import { buildSearchIndex, matchesSettingsSection, parseTerms } from './settingsSearch';

describe('parseTerms', () => {
  it('splits, trims, lowercases and drops empties', () => {
    expect(parseTerms(' GPU, Custom Model ,, vram ')).toEqual(['gpu', 'custom model', 'vram']);
    expect(parseTerms(undefined)).toEqual([]);
  });
});

describe('buildSearchIndex', () => {
  it('merges tables and dedupes terms', () => {
    const index = buildSearchIndex([{ gpu: 'gpu, vram' }, { gpu: 'GPU, 顯卡' }]);
    expect(index.gpu).toEqual(['gpu', 'vram', '顯卡']);
  });
});

describe('matchesSettingsSection', () => {
  it('shows every section for an empty query', () => {
    expect(matchesSettingsSection('   ', 'customize', 'Customize')).toBe(true);
  });

  it('matches Traditional Chinese keywords', () => {
    expect(matchesSettingsSection('歷史', 'customize', '自訂')).toBe(true);
    expect(matchesSettingsSection('隱私', 'data', '資料')).toBe(true);
  });

  it('matches Simplified Chinese keywords', () => {
    expect(matchesSettingsSection('历史', 'customize', '自定义')).toBe(true);
    expect(matchesSettingsSection('显卡', 'gpu', 'GPU 加速')).toBe(true);
  });

  it('matches English keywords under a Chinese title', () => {
    expect(matchesSettingsSection('history', 'customize', '自訂')).toBe(true);
    expect(matchesSettingsSection('GPU', 'gpu', '硬體加速')).toBe(true);
  });

  it('finds the multilingual model and its clean mode', () => {
    for (const query of ['cohere', 'multilingual', 'japanese', '韓語', '韩语']) {
      expect(matchesSettingsSection(query, 'model', 'AI Model')).toBe(true);
    }
    for (const query of ['clean', 'verbatim', 'repeated words', '填充詞', '重复字词']) {
      expect(matchesSettingsSection(query, 'recording', 'Recording')).toBe(true);
    }
  });

  it('finds Remove Filler Words by the sounds it removes', () => {
    for (const query of ['um', 'umm', 'uh', 'uhh', 'filler', 'remove', '嗯']) {
      expect(matchesSettingsSection(query, 'recording', 'Recording')).toBe(true);
    }
  });

  it('every model description link points at real text and a real setting', () => {
    const links = MODEL_REGISTRY.filter(m => m.descriptionLink);
    expect(links.length).toBeGreaterThan(0);
    for (const { description, descriptionLink } of links) {
      expect(description).toContain(descriptionLink!.text);
      const hits = Object.keys(en.settingsSearch).filter(section =>
        matchesSettingsSection(descriptionLink!.settingsSearch, section, '')
      );
      expect(hits).toEqual(['recording']);
    }
  });

  it('matches the localized title', () => {
    expect(matchesSettingsSection('快捷', 'hotkeys', '快捷鍵')).toBe(true);
  });

  it('does not match unrelated sections', () => {
    expect(matchesSettingsSection('歷史', 'gpu', 'GPU')).toBe(false);
    expect(matchesSettingsSection('zzz-no-such-term', 'about', 'About')).toBe(false);
  });

  it('has a keyword entry for every section', () => {
    const sections = Object.keys(en.settingsSearch);
    const index = buildSearchIndex([en.settingsSearch]);
    for (const section of sections) expect(index[section]?.length).toBeGreaterThan(0);
  });
});
