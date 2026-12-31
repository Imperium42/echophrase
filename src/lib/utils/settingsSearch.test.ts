// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { readdirSync, readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import en from '#lib/locales/en.json';
import { MODEL_REGISTRY } from '#lib/types/models.ts';
import { matchesSettingsSection, parseTerms } from './settingsSearch';

describe('parseTerms', () => {
  it('splits, trims, lowercases and drops empties', () => {
    expect(parseTerms(' GPU, Custom Model ,, vram ')).toEqual(['gpu', 'custom model', 'vram']);
    expect(parseTerms(undefined)).toEqual([]);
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

  it('finds settings by a word in their name', () => {
    expect(matchesSettingsSection('Show', 'customize', 'Customize')).toBe(true);
    expect(matchesSettingsSection('minimize to', 'customize', 'Customize')).toBe(true);
    expect(matchesSettingsSection('Show', 'recording', 'Recording')).toBe(false);
  });

  // Reads the section components, so a new setting that search cannot find fails here.
  it('finds every setting by its full name', () => {
    const folder = 'src/lib/components/settings/sections/';
    const sectionOf: Record<string, string> = {
      AudioInput: 'audio',
      GpuAcceleration: 'gpu',
      TransformModel: 'transform',
    };
    const nameOf = /(?:label=\{|label: |class="setting-label">\s*\{)t\('(\w+)\.(\w+)'\)/g;
    let found = 0;
    for (const file of readdirSync(folder).filter(f => f.endsWith('Section.svelte'))) {
      const name = file.replace('Section.svelte', '');
      const section = sectionOf[name] ?? name[0].toLowerCase() + name.slice(1);
      for (const [, block, key] of readFileSync(folder + file, 'utf8').matchAll(nameOf)) {
        // Button labels for screen readers, and the dev-only section.
        if (/aria|tooltip/i.test(key) || block === 'common' || section === 'debug') continue;
        const text = (en as unknown as Record<string, Record<string, string>>)[block][key];
        expect(matchesSettingsSection(text, section, ''), `${file}: "${text}"`).toBe(true);
        found++;
      }
    }
    expect(found).toBeGreaterThan(25);
  });

  it('matches the localized title', () => {
    expect(matchesSettingsSection('快捷', 'hotkeys', '快捷鍵')).toBe(true);
  });

  it('does not match unrelated sections', () => {
    expect(matchesSettingsSection('歷史', 'gpu', 'GPU')).toBe(false);
    expect(matchesSettingsSection('zzz-no-such-term', 'about', 'About')).toBe(false);
  });

  it('has a keyword entry for every section', () => {
    for (const [section, csv] of Object.entries(en.settingsSearch)) {
      expect(parseTerms(csv).length, section).toBeGreaterThan(0);
    }
  });
});
