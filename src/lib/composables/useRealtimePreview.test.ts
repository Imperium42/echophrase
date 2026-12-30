// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { get } from 'svelte/store';
import { splitWordUnits, useRealtimePreview } from './useRealtimePreview';

describe('fadeOutNow (Copy Last hover fades the transcript early)', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('fades a shown final transcript right away instead of after the 10s linger', () => {
    const preview = useRealtimePreview();
    preview.handleSegment('Testing one two three.', true, null);
    expect(get(preview.isVisible)).toBe(true);

    preview.fadeOutNow();
    expect(get(preview.isFading)).toBe(true);
    vi.advanceTimersByTime(500);
    expect(get(preview.isVisible)).toBe(false);
    expect(get(preview.text)).toBe('');
  });

  it('does nothing when no transcript is shown', () => {
    const preview = useRealtimePreview();
    preview.fadeOutNow();
    expect(get(preview.isFading)).toBe(false);
    expect(get(preview.isVisible)).toBe(false);
  });
});

describe('long final transcripts', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  const words = (n: number) => Array.from({ length: n }, (_, i) => `w${i}`).join(' ');

  it('keeps the full text, flags more, and does not fade', () => {
    const preview = useRealtimePreview();
    preview.handleSegment(words(45), true, null);
    expect(get(preview.text).split(' ')).toHaveLength(30);
    expect(get(preview.fullText).split(' ')).toHaveLength(45);
    expect(get(preview.hasMore)).toBe(true);
    vi.advanceTimersByTime(60_000);
    expect(get(preview.isVisible)).toBe(true);
    preview.reset();
    expect(get(preview.hasMore)).toBe(false);
    expect(get(preview.fullText)).toBe('');
  });

  it('a short result fades, and hover holds the fade until released', () => {
    const preview = useRealtimePreview();
    preview.handleSegment(words(5), true, null);
    expect(get(preview.hasMore)).toBe(false);
    preview.holdFade();
    vi.advanceTimersByTime(20_000);
    expect(get(preview.isVisible)).toBe(true);
    preview.releaseFade();
    vi.advanceTimersByTime(10_600);
    expect(get(preview.isVisible)).toBe(false);
  });
});

describe('filler words in the preview', () => {
  it('shows the same text as the output for each kind of model', () => {
    const shown = (model: string) => {
      const preview = useRealtimePreview();
      preview.handleSegment('Er kommt um acht.', true, { model, remove_filler_words: true });
      const text = get(preview.fullText);
      preview.reset();
      return text;
    };
    expect(shown('parakeet-tdt-0.6b-v3')).toBe('kommt acht.');
    // This model removes fillers itself; "Er" and "um" are ordinary German words.
    expect(shown('cohere-transcribe-2-nano')).toBe('Er kommt um acht.');
  });
});

describe('splitWordUnits', () => {
  it('splits English by word and keeps the text intact', () => {
    const units = splitWordUnits('I kick my feet, splash.');
    expect(units).toHaveLength(5);
    expect(units.join('')).toBe('I kick my feet, splash.');
  });

  it('splits Chinese into several words so it can page', () => {
    const text = '我是一條小魚。我喜歡夏天，因為我喜歡游泳。';
    const units = splitWordUnits(text);
    expect(units.length).toBeGreaterThan(5);
    expect(units.join('')).toBe(text);
  });

  it('is empty for blank text', () => {
    expect(splitWordUnits('   ')).toEqual([]);
  });
});
