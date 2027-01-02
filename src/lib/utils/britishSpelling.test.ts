// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect } from 'vitest';
import spellings from '#lib/data/british-spelling.json';
import {
  applyEnglishSpellingSetting,
  languagesSharingSpellings,
  toBritishSpelling,
} from './britishSpelling';

describe('toBritishSpelling', () => {
  it('converts the usual spelling families', () => {
    expect(
      toBritishSpelling('my favorite color, organized at the theater, traveling for defense')
    ).toBe('my favourite colour, organised at the theatre, travelling for defence');
  });

  it('keeps possessives, hyphens and punctuation', () => {
    expect(toBritishSpelling("the color's depth, (color-coded) gray.")).toBe(
      "the colour's depth, (colour-coded) grey."
    );
  });

  it('converts a capitalized word only where a sentence starts', () => {
    expect(toBritishSpelling('Color matters. "Gray is nice." Honor it')).toBe(
      'Colour matters. "Grey is nice." Honour it'
    );
    expect(toBritishSpelling('at the World Trade Center with Mr Gray')).toBe(
      'at the World Trade Center with Mr Gray'
    );
    expect(toBritishSpelling('the COLOR constant')).toBe('the COLOR constant');
  });

  it('leaves identifiers, paths and domains alone', () => {
    const text = 'color_id src/color/x theater.com me@color.org style.color #color color2';
    expect(toBritishSpelling(text)).toBe(text);
  });

  it('leaves words alone when the UK spelling depends on the meaning', () => {
    const text = 'check the program, a story about a tire, draft a license, practice by the meter';
    expect(toBritishSpelling(text)).toBe(text);
  });

  it('leaves UK text, other words and empty text alone', () => {
    const text = 'the colour of the actor in the centre, prize size';
    expect(toBritishSpelling(text)).toBe(text);
    expect(toBritishSpelling('')).toBe('');
  });
});

describe('word list', () => {
  const entries = Object.entries(spellings);

  it('never maps to a word it would change again', () => {
    expect(entries.filter(([, uk]) => uk in spellings)).toEqual([]);
  });

  it('has no slur, no pair that is another word, and no rare-word data errors', () => {
    for (const word of [
      'fagot',
      'asshole',
      'math',
      'adapter',
      'penne',
      'perv',
      'et',
      'dike',
      'ecus',
    ]) {
      expect(spellings, word).not.toHaveProperty(word);
    }
  });
});

describe('applyEnglishSpellingSetting', () => {
  it('only runs when UK is chosen', () => {
    expect(applyEnglishSpellingSetting('color', null)).toBe('color');
    expect(applyEnglishSpellingSetting('color', { english_spelling: 'us' })).toBe('color');
    expect(applyEnglishSpellingSetting('color', { english_spelling: 'uk' })).toBe('colour');
  });

  it('converts English words inside another language', () => {
    expect(applyEnglishSpellingSetting('這個 color 很好看', { english_spelling: 'uk' })).toBe(
      '這個 colour 很好看'
    );
  });
});

describe('languagesSharingSpellings', () => {
  it('lists the other Latin-alphabet languages', () => {
    expect(languagesSharingSpellings([])).toEqual([]);
    expect(languagesSharingSpellings(['en-GB', 'zh', 'ja', 'ru'])).toEqual([]);
    expect(languagesSharingSpellings(['en', 'es', 'fr'])).toEqual(['es', 'fr']);
  });
});
