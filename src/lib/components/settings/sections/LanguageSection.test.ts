// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { beforeEach, describe, it, expect, vi } from 'vitest';
import { fireEvent, render } from '@testing-library/svelte';
import { writable } from 'svelte/store';
import type { TauriSettings } from '#lib/composables/useTauriSettings.ts';
import en from '#lib/locales/en.json';
import { setLocale } from '#lib/locales/index.ts';
import LanguageSection from './LanguageSection.svelte';

const updateSetting = vi.fn(async () => {});
const settings = writable<TauriSettings | null>(null);
vi.mock('../context', () => ({ getSettingsContext: () => ({ settings, updateSetting }) }));

const NAME = en.languageSettings.englishSpelling;

describe('English Spelling in the Language section', () => {
  beforeEach(() => {
    updateSetting.mockClear();
    setLocale('en');
  });

  function open(spoken_languages: string[], english_spelling?: 'us' | 'uk') {
    settings.set({ spoken_languages, english_spelling } as unknown as TauriSettings);
    return render(LanguageSection, { onChangeModel: () => {} });
  }

  it('shows US by default and saves UK when picked', async () => {
    const { getByLabelText } = open(['en']);
    const select = getByLabelText(NAME) as HTMLSelectElement;
    expect(select.value).toBe('us');
    await fireEvent.change(select, { target: { value: 'uk' } });
    expect(updateSetting).toHaveBeenCalledWith('english_spelling', 'uk');
  });

  it('is off, and says why, while another Latin-alphabet language is spoken', () => {
    const { getByLabelText, getByText } = open(['en', 'es'], 'uk');
    expect(getByLabelText(NAME)).toBeDisabled();
    expect(getByText(en.languageSettings.englishSpellingNote)).toBeInTheDocument();
  });

  it.each([[[]], [['ja']]])('is off, and says why, when %j leaves English out', languages => {
    const { getByLabelText, getByText } = open(languages, 'uk');
    expect(getByLabelText(NAME)).toBeDisabled();
    expect((getByLabelText(NAME) as HTMLSelectElement).value).toBe('us');
    expect(getByText(en.languageSettings.englishSpellingNoteAdd)).toBeInTheDocument();
  });
});
