<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  /**
   * Language Section
   *
   * Three choices, side by side so they are not mistaken for one:
   * - UI Language: the app's display language. Each option shows the language's native
   *   name, its name in the current UI language when that differs, and a BETA marker
   *   for incomplete translations.
   * - Spoken Languages: the languages the user dictates in (`spoken_languages`). None =
   *   the model detects; one = models that can be told a language always use it;
   *   several = the model still detects (no model can be limited to a set), and the
   *   choice drives the coverage warning here and the model picker's filter.
   * - English Spelling: US or UK, applied to the finished transcript whatever the
   *   spoken languages are.
   */

  import { SettingsSection, HintTooltip } from '../primitives';
  import { getSettingsContext } from '../context';
  import { locale, setLocale, t } from '#lib/locales/index.ts';
  import { LOCALES, isValidLocale } from '#lib/locales/index.ts';
  import { modelStore } from '#lib/stores/modelStore.ts';
  import { getAvailableModels, getModelById } from '#lib/types/models.ts';
  import { languagesSharingSpellings } from '#lib/utils/britishSpelling.ts';
  import { missingLanguages } from '#lib/utils/modelCompatibility.ts';
  import {
    bareLanguageCode,
    languageLabel,
    languageList,
    languageName,
    sortByLanguageName,
  } from '#lib/utils/languageNames.ts';
  import { tooltip } from '#lib/actions/tooltip.ts';
  import { Icon } from '#lib/icons/index.ts';

  /** Same cap as Rust `MAX_SPOKEN_LANGUAGES`. */
  const MAX_SPOKEN_LANGUAGES = 8;

  interface Props {
    /** Opens the model picker, for a chosen language the current model lacks. */
    onChangeModel: () => void;
  }

  let { onChangeModel }: Props = $props();

  const { settings, updateSetting } = getSettingsContext();

  function handleChange(event: Event): void {
    const value = (event.currentTarget as HTMLSelectElement).value;
    if (isValidLocale(value)) setLocale(value);
  }

  function optionLabel(code: string, name: string, beta: boolean | undefined): string {
    const localized = t(`languageSettings.${code}`);
    const parts = [name];
    // Skip our wrapping parens when the name already has its own: "Chinese (Traditional)".
    if (localized !== name) parts.push(localized.includes('(') ? localized : `(${localized})`);
    if (beta) parts.push(t('languageSettings.beta'));
    return parts.join(' ');
  }

  const spoken = $derived($settings?.spoken_languages ?? []);
  const model = $derived(getModelById($modelStore.selectedModel));
  /** Null when the model's languages are not known (or none is set up). */
  const modelCodes = $derived(model?.languageCodes ?? null);

  /** Every language some model in the picker knows, minus the chosen ones. */
  const offered = $derived.by(() => {
    const chosen = new Set(spoken.map(bareLanguageCode));
    const all = new Set(getAvailableModels().flatMap(m => m.languageCodes ?? []));
    return sortByLanguageName(
      [...all].filter(code => !chosen.has(code)),
      locale.current
    );
  });
  const offeredByModel = $derived(offered.filter(code => modelCodes?.includes(code) ?? true));
  const offeredElsewhere = $derived(offered.filter(code => !(modelCodes?.includes(code) ?? true)));

  const missing = $derived(model ? missingLanguages(model, spoken) : []);
  /** One language is forced only where the model can be told it, or knows nothing else. */
  const forcesTheOne = $derived(
    spoken.length === 1 && (model?.supportsLanguageHint === true || modelCodes?.length === 1)
  );
  const note = $derived.by(() => {
    if (spoken.length === 0) return t('languageSettings.spokenNoteNone');
    const languages = languageList(spoken, locale.current);
    if (forcesTheOne) return t('languageSettings.spokenNoteOne', { language: languages });
    if (model && modelCodes && !model.supportsLanguageHint) {
      return t('languageSettings.spokenNoteModelDetects', { model: model.name });
    }
    return t('languageSettings.spokenNoteSeveral');
  });

  /**
   * Two or more languages on a model that is weak at a switch inside one sentence. No note
   * when the model's languages are unknown, or when every model handles it.
   */
  const weakAtMixing = $derived(
    spoken.length >= 2 &&
      model !== undefined &&
      modelCodes !== null &&
      !model.supportsMixedLanguages
  );
  /** A model that does handle it and knows every chosen language, if there is one. */
  const betterAtMixing = $derived(
    getAvailableModels().find(
      other => other.supportsMixedLanguages && missingLanguages(other, spoken).length === 0
    )
  );

  function addLanguage(event: Event): void {
    const select = event.currentTarget as HTMLSelectElement;
    const code = select.value;
    // Back to the "Add a language" entry: the select is a menu, not a value.
    select.value = '';
    if (!code || spoken.includes(code)) return;
    void updateSetting('spoken_languages', [...spoken, code]);
  }

  const spelling = $derived($settings?.english_spelling ?? 'us');
  /** Languages in which UK spelling can change a word too, for the note. */
  const sharing = $derived(spelling === 'uk' ? languagesSharingSpellings(spoken) : []);

  function changeSpelling(event: Event): void {
    const value = (event.currentTarget as HTMLSelectElement).value;
    void updateSetting('english_spelling', value === 'uk' ? 'uk' : 'us');
  }

  function removeLanguage(code: string): void {
    void updateSetting(
      'spoken_languages',
      spoken.filter(other => other !== code)
    );
  }
</script>

<SettingsSection
  id="language"
  title={t('languageSettings.title')}
  icon="M21 12a9 9 0 01-9 9m9-9a9 9 0 00-9-9m9 9H3m9 9a9 9 0 01-9-9m9 9c1.657 0 3-4.03 3-9s-1.343-9-3-9m0 18c-1.657 0-3-4.03-3-9s1.343-9 3-9m-9 9a9 9 0 019-9"
>
  <div class="setting-row">
    <span class="setting-label">{t('languageSettings.uiLanguage')}</span>
    <div class="select-wrapper">
      <select class="select-field" value={locale.current} onchange={handleChange}>
        {#each LOCALES as info (info.code)}
          <option value={info.code}>{optionLabel(info.code, info.name, info.beta)}</option>
        {/each}
      </select>
      <svg class="select-arrow" fill="none" stroke="currentColor" viewBox="0 0 24 24">
        <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 9l-7 7-7-7"
        ></path>
      </svg>
    </div>
  </div>

  <div class="setting-row spoken-row">
    <span class="setting-label spoken-label">
      {t('languageSettings.spokenLanguages')}
      <HintTooltip hint={t('languageSettings.spokenHint')} />
    </span>
    <div class="spoken-control">
      {#if spoken.length < MAX_SPOKEN_LANGUAGES && offered.length > 0}
        <div class="select-wrapper add-wrapper">
          <select
            class="select-field"
            value=""
            aria-label={t('languageSettings.spokenAdd')}
            onchange={addLanguage}
          >
            <option value="" disabled hidden>
              {spoken.length === 0
                ? t('languageSettings.spokenAuto')
                : t('languageSettings.spokenAdd')}
            </option>
            {#if model && modelCodes && offeredElsewhere.length > 0}
              <optgroup
                label={t('languageSettings.spokenGroupModel', {
                  model: model.shortName ?? model.name,
                })}
              >
                {#each offeredByModel as code (code)}
                  <option value={code}>{languageLabel(code, locale.current)}</option>
                {/each}
              </optgroup>
              <optgroup label={t('languageSettings.spokenGroupOther')}>
                {#each offeredElsewhere as code (code)}
                  <option value={code}>{languageLabel(code, locale.current)}</option>
                {/each}
              </optgroup>
            {:else}
              {#each offered as code (code)}
                <option value={code}>{languageLabel(code, locale.current)}</option>
              {/each}
            {/if}
          </select>
          <svg class="select-arrow" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 9l-7 7-7-7"
            ></path>
          </svg>
        </div>
      {/if}
    </div>
  </div>
  {#if spoken.length > 0}
    <div class="spoken-chips">
      {#each spoken as code (code)}
        <span class="language-chip" use:tooltip={{ text: languageLabel(code, locale.current) }}>
          {languageName(code, locale.current)}
          <button
            class="chip-remove"
            aria-label={t('languageSettings.spokenRemove', {
              language: languageName(code, locale.current),
            })}
            onclick={() => removeLanguage(code)}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" aria-hidden="true">
              <path stroke-linecap="round" stroke-width="2.5" d="M6 6l12 12M18 6L6 18"></path>
            </svg>
          </button>
        </span>
      {/each}
    </div>
  {/if}
  {#if model && missing.length > 0}
    <p class="spoken-note missing" role="status">
      <Icon name="warning" size={14} class="inline align-text-bottom text-amber-300" />
      {t('languageSettings.spokenWarningMissing', {
        model: model.name,
        languages: languageList(missing, locale.current),
      })}
      <button class="choose-model-btn" onclick={onChangeModel}>
        {t('languageSettings.spokenChooseModel')}
      </button>
    </p>
  {:else if model && weakAtMixing}
    <p class="spoken-note" role="status">
      <Icon name="warning" size={14} class="inline align-text-bottom text-amber-300" />
      {betterAtMixing
        ? t('languageSettings.spokenNoteMixed', { model: model.name, better: betterAtMixing.name })
        : t('languageSettings.spokenNoteMixedNoBetter', { model: model.name })}
      {#if betterAtMixing}
        <button class="choose-model-btn plain" onclick={onChangeModel}>
          {t('languageSettings.spokenChooseModel')}
        </button>
      {/if}
    </p>
  {:else}
    <p class="spoken-note">{note}</p>
  {/if}

  <div class="setting-row">
    <span class="setting-label spoken-label">
      {t('languageSettings.englishSpelling')}
      <HintTooltip hint={t('languageSettings.englishSpellingHint')} />
    </span>
    <div class="select-wrapper">
      <select
        class="select-field"
        value={spelling}
        aria-label={t('languageSettings.englishSpelling')}
        onchange={changeSpelling}
      >
        <option value="us">{t('languageSettings.englishSpellingUs')}</option>
        <option value="uk">{t('languageSettings.englishSpellingUk')}</option>
      </select>
      <svg class="select-arrow" fill="none" stroke="currentColor" viewBox="0 0 24 24">
        <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 9l-7 7-7-7"
        ></path>
      </svg>
    </div>
  </div>
  {#if sharing.length > 0}
    <p class="spoken-note">
      {t('languageSettings.englishSpellingNote', {
        languages: languageList(sharing, locale.current),
      })}
    </p>
  {/if}
</SettingsSection>

<style>
  /* `.setting-row` / `.setting-label` come from app.css. Do not redeclare
     the row's padding here: the global rule pairs it with a negative margin,
     and zeroing the side padding pushed the label under the clip edge. */

  .select-wrapper {
    position: relative;
    flex: 1;
    min-width: 140px;
    max-width: 220px;
  }

  .select-field {
    width: 100%;
    padding: 0.375rem 1.75rem 0.375rem 0.625rem;
    background: rgba(255, 255, 255, 0.04);
    border: none;
    border-radius: 0.25rem;
    font-size: 0.75rem;
    color: #a1a1aa;
    cursor: pointer;
    appearance: none;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    transition:
      background 0.15s ease,
      color 0.15s ease;
  }

  .select-field:hover {
    background: rgba(255, 255, 255, 0.06);
    color: #d4d4d8;
  }

  .select-field:focus {
    outline: none;
    background: rgba(255, 255, 255, 0.08);
  }

  .spoken-label {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
  }

  .spoken-control {
    display: flex;
    justify-content: flex-end;
    min-width: 0;
  }

  /* The chosen languages sit on their own row(s), under the "Add a language" menu. */
  .spoken-chips {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 0.375rem;
    margin-bottom: 0.375rem;
  }

  .language-chip {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    padding: 0.375rem 0.375rem 0.375rem 0.625rem;
    background: rgba(255, 255, 255, 0.08);
    border-radius: 0.25rem;
    font-size: 0.75rem;
    color: #d4d4d8;
    white-space: nowrap;
  }

  .chip-remove {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 1rem;
    height: 1rem;
    padding: 0;
    background: transparent;
    border: none;
    border-radius: 0.1875rem;
    color: #71717a;
    cursor: pointer;
    transition:
      background 0.15s ease,
      color 0.15s ease;
  }

  .chip-remove:hover,
  .chip-remove:focus-visible {
    background: rgba(255, 255, 255, 0.1);
    color: #e4e4e7;
    outline: none;
  }

  .chip-remove svg {
    width: 0.625rem;
    height: 0.625rem;
  }

  .add-wrapper {
    flex: 0 1 auto;
    min-width: 130px;
    max-width: 160px;
  }

  .spoken-note {
    margin: 0 0 0.375rem;
    font-size: 0.6875rem;
    line-height: 1.4;
    color: #71717a;
    text-align: right;
  }

  .spoken-note.missing {
    color: #fcd34d;
  }

  .choose-model-btn {
    margin-left: 0.25rem;
    padding: 0.125rem 0.375rem;
    background: rgba(245, 158, 11, 0.15);
    border: none;
    border-radius: 0.25rem;
    font-size: 0.6875rem;
    color: #fcd34d;
    cursor: pointer;
    transition: background 0.15s ease;
  }

  .choose-model-btn:hover,
  .choose-model-btn:focus-visible {
    background: rgba(245, 158, 11, 0.25);
    outline: none;
  }

  .choose-model-btn.plain {
    background: rgba(255, 255, 255, 0.06);
    color: #a1a1aa;
  }

  .choose-model-btn.plain:hover,
  .choose-model-btn.plain:focus-visible {
    background: rgba(255, 255, 255, 0.1);
    color: #d4d4d8;
  }

  .select-arrow {
    position: absolute;
    right: 0.5rem;
    top: 50%;
    transform: translateY(-50%);
    width: 0.875rem;
    height: 0.875rem;
    color: #52525b;
    pointer-events: none;
  }
</style>
