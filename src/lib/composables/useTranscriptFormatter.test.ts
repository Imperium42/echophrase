// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect } from 'vitest';
import {
  appendTrailingSpace,
  appendTrailingSpaceIfIncomplete,
  applyFillerWordSetting,
  applyTextRules,
  TEXT_RULE_SETTING_KEYS,
  convertSpokenPunctuation,
  fixBrandName,
} from './useTranscriptFormatter';
import { matchesSettingsSection } from '#lib/utils/settingsSearch.ts';
import en from '#lib/locales/en.json';
import zhTW from '#lib/locales/zh-TW.json';
import zhCN from '#lib/locales/zh-CN.json';

describe('applyFillerWordSetting', () => {
  const parakeet = 'parakeet-tdt-0.6b-v3';
  const cohere = 'cohere-transcribe-2-nano';

  it('removes fillers unless the setting is off', () => {
    expect(applyFillerWordSetting('So um hello', { model: parakeet })).toBe('So hello');
    expect(applyFillerWordSetting('So um hello', null)).toBe('So hello');
    expect(
      applyFillerWordSetting('So um hello', { model: parakeet, remove_filler_words: false })
    ).toBe('So um hello');
  });

  it('leaves the text of a model that cleans its own transcripts alone', () => {
    // "um" and "er" are ordinary German words.
    const german = 'Er kommt um acht.';
    expect(applyFillerWordSetting(german, { model: cohere, remove_filler_words: true })).toBe(
      german
    );
  });
});

describe('the English filler rule and Spoken Languages', () => {
  const parakeet = 'parakeet-tdt-0.6b-v3';
  const german = 'Er kommt um acht.';
  const withSpoken = (text: string, spoken_languages: string[]) =>
    applyFillerWordSetting(text, { model: parakeet, spoken_languages });

  it('is skipped when English is not a spoken language', () => {
    expect(withSpoken(german, ['de'])).toBe(german);
    expect(withSpoken('Um carro novo', ['pt', 'es'])).toBe('Um carro novo');
  });

  it('runs when English is one of them, or none is chosen', () => {
    expect(withSpoken('So um hello', ['en'])).toBe('So hello');
    expect(withSpoken('So um hello', ['de', 'en-US'])).toBe('So hello');
    expect(withSpoken('So um hello', [])).toBe('So hello');
  });

  it('reports no filler rule for a skipped language', () => {
    const result = applyTextRules(
      german,
      { model: parakeet, spoken_languages: ['de'] },
      { trailingSpace: false }
    );
    expect(result.applied.map(rule => rule.id)).not.toContain('fillerWords');
  });
});

describe('filler at the start of a sentence', () => {
  const clean = (text: string) => applyFillerWordSetting(text, null);

  it('takes the comma with it and keeps the sentence capitalized', () => {
    expect(clean('Um, we should go.')).toBe('We should go.');
    expect(clean('It works. Uh, we should go.')).toBe('It works. We should go.');
    expect(clean('Really? Um, okay.')).toBe('Really? Okay.');
  });

  it('leaves a filler in the middle of a sentence as before', () => {
    expect(clean('We should, um, go.')).toBe('We should, go.');
  });
});

describe('appendTrailingSpaceIfIncomplete', () => {
  it('appends a space when text lacks sentence-ending punctuation', () => {
    expect(appendTrailingSpaceIfIncomplete('Hello, my name is')).toBe('Hello, my name is ');
    expect(appendTrailingSpaceIfIncomplete('Dylan')).toBe('Dylan ');
  });

  it('does not append when text ends with terminal punctuation', () => {
    expect(appendTrailingSpaceIfIncomplete('Hello.')).toBe('Hello.');
    expect(appendTrailingSpaceIfIncomplete('Really?')).toBe('Really?');
    expect(appendTrailingSpaceIfIncomplete('Stop!')).toBe('Stop!');
  });

  it('normalizes existing trailing whitespace to a single space', () => {
    expect(appendTrailingSpaceIfIncomplete('word   ')).toBe('word ');
  });

  it('leaves empty or whitespace-only text unchanged', () => {
    expect(appendTrailingSpaceIfIncomplete('')).toBe('');
    expect(appendTrailingSpaceIfIncomplete('   ')).toBe('   ');
  });
});

describe('appendTrailingSpace', () => {
  const both = { incomplete: true, complete: true };

  it('adds a space after complete sentences so dictations do not glue together', () => {
    expect(appendTrailingSpace('Test one, two, three.', both)).toBe('Test one, two, three. ');
    expect(appendTrailingSpace('Really?', both)).toBe('Really? ');
    expect(appendTrailingSpace('Stop!', both)).toBe('Stop! ');
  });

  it('adds a space after incomplete text', () => {
    expect(appendTrailingSpace('Hello, my name is', both)).toBe('Hello, my name is ');
  });

  it('respects each setting independently', () => {
    expect(appendTrailingSpace('Done.', { incomplete: true, complete: false })).toBe('Done.');
    expect(appendTrailingSpace('and then', { incomplete: false, complete: true })).toBe('and then');
    expect(appendTrailingSpace('Done.', { incomplete: false, complete: true })).toBe('Done. ');
  });

  it('collapses existing trailing whitespace to a single space', () => {
    expect(appendTrailingSpace('Done.   ', both)).toBe('Done. ');
  });

  it('leaves empty or whitespace-only text unchanged', () => {
    expect(appendTrailingSpace('', both)).toBe('');
    expect(appendTrailingSpace('   ', both)).toBe('   ');
  });
});

describe('convertSpokenPunctuation', () => {
  it('turns a trailing spoken question mark into a symbol', () => {
    expect(convertSpokenPunctuation('is this working question mark')).toBe('is this working?');
  });

  it('dedupes punctuation the model added around the phrase', () => {
    expect(convertSpokenPunctuation('Is this working? Question mark.')).toBe('Is this working?');
    expect(convertSpokenPunctuation('wow, exclamation mark,')).toBe('wow!');
    expect(convertSpokenPunctuation('Really. Question mark!')).toBe('Really?');
  });

  it('capitalizes the word that follows a converted mark', () => {
    expect(convertSpokenPunctuation("wow exclamation mark that's cool")).toBe("wow! That's cool");
    expect(convertSpokenPunctuation('ready question mark, yes')).toBe('ready? Yes');
  });

  it('accepts "exclamation point" and hyphenated forms', () => {
    expect(convertSpokenPunctuation('stop exclamation point')).toBe('stop!');
    expect(convertSpokenPunctuation('why question-mark')).toBe('why?');
  });

  it('is case-insensitive', () => {
    expect(convertSpokenPunctuation('Done EXCLAMATION MARK')).toBe('Done!');
  });

  it('converts a standalone phrase', () => {
    expect(convertSpokenPunctuation('Question mark.')).toBe('?');
  });

  it('does not touch plurals or unrelated text', () => {
    expect(convertSpokenPunctuation('use two question marks here')).toBe(
      'use two question marks here'
    );
    expect(convertSpokenPunctuation('a questionable mark')).toBe('a questionable mark');
  });

  it('handles empty input', () => {
    expect(convertSpokenPunctuation('')).toBe('');
  });
});

describe('fixBrandName', () => {
  it('joins "Echo phrase" into the app name', () => {
    expect(fixBrandName('I use Echo phrase daily.')).toBe('I use Echophrase daily.');
  });

  it('handles any case, hyphens and the already-joined lowercase form', () => {
    expect(fixBrandName('echo phrase')).toBe('Echophrase');
    expect(fixBrandName('ECHO PHRASE')).toBe('Echophrase');
    expect(fixBrandName('Echo-phrase')).toBe('Echophrase');
    expect(fixBrandName('echophrase rocks')).toBe('Echophrase rocks');
  });

  it('keeps possessives and punctuation around it', () => {
    expect(fixBrandName("Echo phrase's settings, echo phrase!")).toBe(
      "Echophrase's settings, Echophrase!"
    );
  });

  it('leaves the plural and longer words alone', () => {
    expect(fixBrandName('echo phrases')).toBe('echo phrases');
    expect(fixBrandName('echo phrasebook')).toBe('echo phrasebook');
    expect(fixBrandName('the echo of a phrase')).toBe('the echo of a phrase');
  });
});

describe('applyTextRules', () => {
  const allOn = { use_numeric_digits: true };
  const run = (text: string, settings: Parameters<typeof applyTextRules>[1] = allOn) =>
    applyTextRules(text, settings, { trailingSpace: false });
  const ids = (text: string, settings?: Parameters<typeof applyTextRules>[1]) =>
    run(text, settings).applied.map(rule => rule.id);

  it('reports each rule that changed the text, in the order they ran', () => {
    const result = run('Um, I have twelve cats question mark');
    expect(result.text).toBe('I have 12 cats?');
    expect(result.applied.map(rule => rule.id)).toEqual([
      'fillerWords',
      'spokenPunctuation',
      'numericDigits',
    ]);
    expect(result.applied[0]).toEqual({
      id: 'fillerWords',
      before: 'Um, I have twelve cats question mark',
      after: 'I have twelve cats question mark',
    });
    expect(result.applied[2].before).toBe('I have twelve cats?');
  });

  it('reports UK spelling, and treats a word after a spoken "?" as a sentence start', () => {
    const result = run('is it gray question mark color it', {
      english_spelling: 'uk',
      spoken_languages: ['en'],
    });
    expect(result.text).toBe('is it grey? Colour it');
    expect(result.applied.map(rule => rule.id)).toEqual(['spokenPunctuation', 'britishSpelling']);
  });

  it('reports nothing when no rule changed the text', () => {
    expect(run('I have cats.')).toEqual({
      text: 'I have cats.',
      applied: [],
      cleanedByModel: null,
    });
  });

  it('does not report the filler rule for spaces it only tidied', () => {
    expect(ids('Hello  there .')).toEqual([]);
  });

  it('does not report a rule that is turned off', () => {
    const off = {
      remove_filler_words: false,
      convert_spoken_punctuation: false,
      use_numeric_digits: false,
    };
    const text = 'Um, twelve cats question mark';
    expect(run(text, off)).toEqual({ text, applied: [], cleanedByModel: null });
    const nanoOff = { ...off, model: 'cohere-transcribe-2-nano' };
    expect(run(text, nanoOff).cleanedByModel).toBeNull();
  });

  it('does not report the filler rule for a model that cleans by itself', () => {
    const result = run('Um, twelve cats', { ...allOn, model: 'cohere-transcribe-2-nano' });
    expect(result.applied.map(rule => rule.id)).toEqual(['numericDigits']);
    expect(result.cleanedByModel).toBe('cohere-transcribe-2-nano');
  });

  it('adds the trailing space only when asked', () => {
    const spaced = applyTextRules('Hello.', null, { trailingSpace: true });
    expect(spaced.text).toBe('Hello. ');
    expect(spaced.applied).toEqual([]);
  });

  it("finds each rule's setting when Settings is searched for its name", () => {
    for (const locale of [en, zhTW, zhCN]) {
      for (const key of Object.values(TEXT_RULE_SETTING_KEYS)) {
        const [block, name] = key.split('.');
        const settingName = (locale as unknown as Record<string, Record<string, string>>)[block][
          name
        ];
        expect(settingName, key).toBeTruthy();
        const section = block.replace('Settings', '');
        expect(matchesSettingsSection(settingName, section, ''), settingName).toBe(true);
      }
    }
  });
});
