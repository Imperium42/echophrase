// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect } from 'vitest';
import { diffChangedWords, MAX_DIFF_WORDS } from './wordDiff';

const changed = (before: string, after: string) =>
  diffChangedWords(before, after)
    .segments.filter(segment => segment.changed)
    .map(segment => segment.text);

describe('diffChangedWords', () => {
  it('marks removed filler words and counts them', () => {
    const diff = diffChangedWords('One, uhhh, two ummm, three', 'One, two, three');
    expect(changed('One, uhhh, two ummm, three', 'One, two, three')).toEqual(['uhhh,', 'ummm,']);
    expect(diff.count).toBe(2);
    expect(diff.segments.map(segment => segment.text).join('')).toBe('One, uhhh, two ummm, three');
  });

  it('ignores a moved comma and a new capital letter', () => {
    expect(changed('Um, we should go.', 'We should go.')).toEqual(['Um,']);
  });

  it('marks number words that became digits, a run of them once', () => {
    const diff = diffChangedWords(
      'I have twenty one cats and two dogs',
      'I have 21 cats and 2 dogs'
    );
    expect(diff.segments.filter(segment => segment.changed).map(segment => segment.text)).toEqual([
      'twenty one',
      'two',
    ]);
    expect(diff.count).toBe(2);
  });

  it('marks spoken punctuation', () => {
    expect(changed('Is it done question mark', 'Is it done?')).toEqual(['question mark']);
  });

  it('marks nothing when the texts match', () => {
    expect(diffChangedWords('Same text.', 'Same text. ')).toEqual({
      segments: [{ text: 'Same text.', changed: false }],
      count: 0,
    });
  });

  it('skips very long texts', () => {
    const long = Array.from({ length: MAX_DIFF_WORDS + 1 }, () => 'word').join(' ');
    expect(diffChangedWords(long, 'word').count).toBe(0);
  });
});
