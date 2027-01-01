<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  /**
   * The model list of the model download dialog, with its two view filters.
   *
   * - Languages (voice models): a multi-check list, pre-filled by the parent from
   *   Settings > Language > Spoken Languages. A view filter only.
   * - Hardware: "This PC" or "Show all".
   *
   * Nothing is hidden outright: there are only a handful of models, so a filter that
   * removed rows would make the list look broken. Models that do not match move under a
   * collapsed line that says why.
   */

  import { locale, t } from '#lib/locales/index.ts';
  import type { ModelCategory } from '#lib/types/models.ts';
  import ModelDownloadRow from './ModelDownloadRow.svelte';
  import { MODEL_REGISTRY, type ModelDefinition } from '#lib/types/models.ts';
  import { isCpuSlowFor, missingLanguages } from '#lib/utils/modelCompatibility.ts';
  import { languageLabel, languageList, sortByLanguageName } from '#lib/utils/languageNames.ts';

  interface Props {
    category: ModelCategory;
    /** Every model of the category, in registry order. */
    models: ModelDefinition[];
    downloadedModels: Record<string, boolean>;
    selectedModel: string;
    filterLanguages: string[];
    showAllHardware: boolean;
    hasVram: boolean;
    gpuDisplayString: string | null;
    /** Physical CPU cores, or null when unknown. */
    cpuCores: number | null;
    onFilterLanguagesChange: (codes: string[]) => void;
    onShowAllHardwareChange: (v: boolean) => void;
    onSelectModel: (id: string) => void;
    isModelCompatible: (model: ModelDefinition) => boolean;
    isRecommendedModel: (id: string) => boolean;
    getGpuTooltip: (rec: string) => string | null;
  }

  let {
    category,
    models,
    downloadedModels,
    selectedModel,
    filterLanguages,
    showAllHardware,
    hasVram,
    gpuDisplayString,
    cpuCores,
    onFilterLanguagesChange,
    onShowAllHardwareChange,
    onSelectModel,
    isModelCompatible,
    isRecommendedModel,
    getGpuTooltip,
  }: Props = $props();

  const filtersLanguages = $derived(category === 'transcription');
  const languages = $derived(filtersLanguages ? filterLanguages : []);

  /** Every language some model of the list knows, by name. */
  const languageOptions = $derived(
    sortByLanguageName([...new Set(models.flatMap(m => m.languageCodes ?? []))], locale.current)
  );

  const covering = $derived(models.filter(m => missingLanguages(m, languages).length === 0));
  const withoutLanguages = $derived(models.filter(m => missingLanguages(m, languages).length > 0));
  const matching = $derived(covering.filter(m => showAllHardware || isModelCompatible(m)));
  const needsHardware = $derived(covering.filter(m => !showAllHardware && !isModelCompatible(m)));

  let languagesOpen = $state(false);
  let withoutLanguagesOpen = $state(false);
  let needsHardwareOpen = $state(false);

  function toggleLanguage(code: string, checked: boolean): void {
    onFilterLanguagesChange(
      checked ? [...filterLanguages, code] : filterLanguages.filter(other => other !== code)
    );
  }
</script>

{#snippet row(model: ModelDefinition, note: string | undefined)}
  {@const isDownloaded = !!downloadedModels[model.id]}
  <ModelDownloadRow
    {model}
    isSelected={selectedModel === model.id && isDownloaded}
    {isDownloaded}
    isGpuRecommended={isRecommendedModel(model.id)}
    isIncompatible={!isModelCompatible(model)}
    gpuTooltip={getGpuTooltip(model.gpuRecommendation)}
    note={note ??
      (isCpuSlowFor(model, cpuCores)
        ? t('modelDownload.rowSlowCpu', { count: String(cpuCores ?? 0) })
        : undefined)}
    onSelect={onSelectModel}
  />
{/snippet}

{#snippet chevron(open: boolean)}
  <svg class="chevron" class:open fill="none" stroke="currentColor" viewBox="0 0 24 24">
    <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 9l-7 7-7-7"></path>
  </svg>
{/snippet}

<!-- min-h reserves space for ~2 cards + separator + coming-soon card so toggling filters
     doesn't collapse the modal body height -->
<div class="space-y-2 min-h-[280px] max-h-[400px] overflow-y-auto pr-1 model-list">
  {#if filtersLanguages || hasVram}
    <div class="filter-row">
      {#if filtersLanguages}
        <button
          class="filter-button"
          aria-expanded={languagesOpen}
          onclick={() => (languagesOpen = !languagesOpen)}
        >
          <span class="filter-name">{t('modelDownload.filterLanguages')}</span>
          <span class="filter-value">
            {languages.length > 0
              ? languageList(languages, locale.current)
              : t('modelDownload.filterLanguagesAny')}
          </span>
          {@render chevron(languagesOpen)}
        </button>
      {/if}
      {#if hasVram}
        <label class="filter-select">
          <span class="filter-name">{t('modelDownload.filterHardware')}</span>
          <select
            value={showAllHardware ? 'all' : 'this'}
            onchange={e => onShowAllHardwareChange(e.currentTarget.value === 'all')}
          >
            <option value="this">
              {t('modelDownload.hardwareThisPc')}
            </option>
            <option value="all">{t('modelDownload.hardwareAll')}</option>
          </select>
          {@render chevron(false)}
        </label>
      {/if}
    </div>
    {#if filtersLanguages && languagesOpen}
      <div class="language-options" role="group" aria-label={t('modelDownload.filterLanguages')}>
        {#each languageOptions as code (code)}
          <label class="filter-checkbox">
            <input
              type="checkbox"
              checked={filterLanguages.includes(code)}
              onchange={e => toggleLanguage(code, e.currentTarget.checked)}
            />
            <span>{languageLabel(code, locale.current)}</span>
          </label>
        {/each}
      </div>
    {/if}
  {/if}

  {#each matching as model (model.id)}
    {@render row(model, undefined)}
  {/each}

  {#if withoutLanguages.length > 0}
    <button
      class="group-toggle"
      aria-expanded={withoutLanguagesOpen}
      onclick={() => (withoutLanguagesOpen = !withoutLanguagesOpen)}
    >
      {@render chevron(withoutLanguagesOpen)}
      {t('modelDownload.groupWithoutLanguages', { count: String(withoutLanguages.length) })}
    </button>
    {#if withoutLanguagesOpen}
      {#each withoutLanguages as model (model.id)}
        {@render row(
          model,
          t('modelDownload.rowWithoutLanguages', {
            languages: languageList(missingLanguages(model, languages), locale.current),
          })
        )}
      {/each}
    {/if}
  {/if}

  {#if needsHardware.length > 0}
    <button
      class="group-toggle"
      aria-expanded={needsHardwareOpen}
      onclick={() => (needsHardwareOpen = !needsHardwareOpen)}
    >
      {@render chevron(needsHardwareOpen)}
      {t('modelDownload.groupNeedsHardware', { count: String(needsHardware.length) })}
    </button>
    {#if needsHardwareOpen}
      {#each needsHardware as model (model.id)}
        {@render row(model, undefined)}
      {/each}
    {/if}
  {/if}

  <!-- Separator -->
  <div class="border-t border-zinc-700/50 my-3"></div>

  <!-- Coming-soon entries (same category only) -->
  {#each MODEL_REGISTRY.filter(m => m.isComingSoon && m.category === category) as model (model.id)}
    <div class="model-card-coming-soon w-full px-4 py-3 rounded-xl text-left">
      <div class="flex items-start justify-between gap-3">
        <div class="flex-1 min-w-0">
          <div class="flex items-center gap-2 flex-wrap mb-1">
            <span class="font-semibold text-zinc-500">{model.name}</span>
            <span class="badge-coming-soon">{t('badges.comingSoon')}</span>
          </div>
          <p class="text-xs text-zinc-600 mt-1">{model.description}</p>
        </div>
        <div class="flex-shrink-0 mt-1">
          <div class="w-6 h-6 rounded-full bg-zinc-800/50 flex items-center justify-center">
            <svg class="w-4 h-4 text-zinc-600" fill="currentColor" viewBox="0 0 24 24">
              <path
                fill-rule="evenodd"
                d="M12 1.5a5.25 5.25 0 00-5.25 5.25v3a3 3 0 00-3 3v6.75a3 3 0 003 3h10.5a3 3 0 003-3v-6.75a3 3 0 00-3-3v-3c0-2.9-2.35-5.25-5.25-5.25zm3.75 8.25v-3a3.75 3.75 0 10-7.5 0v3h7.5z"
                clip-rule="evenodd"
              />
            </svg>
          </div>
        </div>
      </div>
    </div>
  {/each}
</div>

{#if gpuDisplayString}
  <div class="gpu-recommendation-footer">
    {t('modelDownload.recommendingFor', { gpu: gpuDisplayString })}
  </div>
{/if}

<style>
  .model-list {
    cursor: default;
    user-select: none;
    padding-bottom: 1.25rem;
  }

  .model-list::-webkit-scrollbar {
    width: 4px;
  }
  .model-list::-webkit-scrollbar-track {
    background: transparent;
  }
  .model-list::-webkit-scrollbar-thumb {
    background: rgba(255, 255, 255, 0.08);
    border-radius: 2px;
  }
  .model-list::-webkit-scrollbar-thumb:hover {
    background: rgba(255, 255, 255, 0.15);
  }

  .filter-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.25rem 0;
  }

  /* Both filters look like one control: a muted name, then the value. */
  .filter-button,
  .filter-select {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    min-width: 0;
    padding: 0.375rem 0.5rem;
    background: rgba(255, 255, 255, 0.04);
    border: none;
    border-radius: 0.25rem;
    font-size: 0.75rem;
    color: #d4d4d8;
    cursor: pointer;
    transition: background 0.15s ease;
  }

  .filter-button:hover,
  .filter-select:hover {
    background: rgba(255, 255, 255, 0.06);
  }

  .filter-name {
    flex-shrink: 0;
    color: #71717a;
  }

  .filter-value {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .filter-button {
    flex: 0 1 auto;
  }

  .filter-select {
    flex-shrink: 0;
  }

  /* The select carries the padding, not the label around it: the dropdown list is as wide
     as the select and takes its text inset from it, so a bare select gave a cramped list.
     The negative margins lay that padding over the label's own and under the chevron. */
  .filter-select select {
    min-width: 0;
    margin: -0.375rem -1.75rem -0.375rem -0.375rem;
    padding: 0.375rem 1.75rem 0.375rem 0.375rem;
    background: transparent;
    border: none;
    font-size: 0.75rem;
    color: #d4d4d8;
    cursor: pointer;
    appearance: none;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .filter-select select:focus {
    outline: none;
  }

  .filter-select option {
    padding: 0.375rem 0.625rem;
  }

  .filter-select :global(.chevron) {
    pointer-events: none;
  }

  .chevron {
    flex-shrink: 0;
    width: 0.875rem;
    height: 0.875rem;
    color: #71717a;
    transition: transform 0.15s ease;
  }

  .chevron.open {
    transform: rotate(180deg);
  }

  .language-options {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(9rem, 1fr));
    gap: 0 0.75rem;
    /* 39 languages: its own short scroller, so the models stay in view. */
    max-height: 9.5rem;
    overflow-y: auto;
    padding: 0.375rem 0.5rem;
    background: rgba(255, 255, 255, 0.02);
    border-radius: 0.375rem;
  }

  .group-toggle {
    display: block;
    width: 100%;
    padding: 0.375rem 0.25rem;
    background: transparent;
    border: none;
    font-size: 0.75rem;
    color: #71717a;
    cursor: pointer;
    text-align: left;
  }

  .group-toggle .chevron {
    display: inline-block;
    margin-right: 0.25rem;
    vertical-align: -0.125rem;
  }

  .group-toggle:hover {
    color: #a1a1aa;
  }

  .filter-checkbox {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.75rem;
    color: #a1a1aa;
    cursor: pointer;
    padding: 0.25rem 0;
    user-select: none;
  }

  .filter-checkbox input[type='checkbox'] {
    width: 0.875rem;
    height: 0.875rem;
    border-radius: 0.25rem;
    border: 1px solid #3f3f46;
    background: rgba(255, 255, 255, 0.02);
    cursor: pointer;
    accent-color: #84cc16;
  }

  .filter-checkbox:hover {
    color: #d4d4d8;
  }

  .model-card-coming-soon {
    opacity: 0.4;
    cursor: not-allowed;
    background: rgba(255, 255, 255, 0.02);
    border: 1px solid rgba(255, 255, 255, 0.04);
  }

  .badge-coming-soon {
    font-size: 0.5625rem;
    font-weight: 600;
    padding: 0.125rem 0.375rem;
    border-radius: 0.25rem;
    background: rgba(113, 113, 122, 0.1);
    color: #71717a;
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .gpu-recommendation-footer {
    position: absolute;
    bottom: 0.75rem;
    left: 0;
    right: 0;
    text-align: center;
    font-size: 0.625rem;
    color: #52525b;
    z-index: 10;
    pointer-events: none;
    letter-spacing: 0.01em;
  }
</style>
