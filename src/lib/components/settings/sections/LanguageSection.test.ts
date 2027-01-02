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
// The icon registry pulls in the whole icon set: compiling it takes longer than the tests.
vi.mock('#lib/icons/index.ts', () => ({ Icon: () => {} }));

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

  it.each([[[]], [['ja']], [['en', 'zh']]])('works without a note for %j', languages => {
    const { getByLabelText, queryByText } = open(languages, 'uk');
    const select = getByLabelText(NAME) as HTMLSelectElement;
    expect(select).toBeEnabled();
    expect(select.value).toBe('uk');
    expect(queryByText(/spelled the same/)).toBeNull();
  });

  it('notes that UK can change words of another Latin-alphabet language', () => {
    const { getByLabelText, getByText } = open(['en', 'es'], 'uk');
    expect(getByLabelText(NAME)).toBeEnabled();
    expect(getByText(/spelled the same in Spanish/)).toBeInTheDocument();
  });
});

describe('Spoken Languages menu', () => {
  it.each([
    [[], en.languageSettings.spokenAuto],
    [['en'], en.languageSettings.spokenAdd],
  ])('with %j chosen it reads "%s"', (spoken_languages, text) => {
    settings.set({ spoken_languages } as unknown as TauriSettings);
    const { getByLabelText } = render(LanguageSection, { onChangeModel: () => {} });
    const menu = getByLabelText(en.languageSettings.spokenAdd) as HTMLSelectElement;
    expect(menu.selectedOptions[0].textContent?.trim()).toBe(text);
  });
});
