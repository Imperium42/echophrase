<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  /**
   * A model's one-line description plus its "?" hint. When the model defines
   * `descriptionLink`, that part of the text is a link which opens Settings
   * with the search box pre-filled.
   */

  import { tick } from 'svelte';
  import HintTooltip from '#lib/components/settings/primitives/HintTooltip.svelte';
  import { onboardingStore } from '#lib/stores/onboarding.ts';
  import { pageStore, settingsInitialSearch } from '#lib/stores/pageStore.ts';
  import type { ModelDefinition } from '#lib/types/models.ts';

  interface Props {
    model: ModelDefinition;
    /** Close the dialog this sits in, so Settings is not hidden behind it. */
    onLeave: () => void;
  }

  let { model, onLeave }: Props = $props();

  // Plain text during onboarding: it opens this dialog too, and comes back on
  // top of everything (Settings included) as soon as the dialog closes.
  const link = $derived($onboardingStore.completed ? model.descriptionLink : undefined);
  const linkStart = $derived(link ? model.description.indexOf(link.text) : -1);

  async function openLinkedSetting(search: string) {
    onLeave();
    // Settings may already be open behind the dialog with this same deep-link
    // and a search typed over it: clear first so setting it again registers.
    settingsInitialSearch.set(null);
    await tick();
    pageStore.openSettingsWithSearch(search);
  }
</script>

{#if link && linkStart >= 0}
  {model.description.slice(0, linkStart)}<button
    type="button"
    class="setting-link"
    onclick={() => openLinkedSetting(link.settingsSearch)}>{link.text}</button
  >{model.description.slice(linkStart + link.text.length)}
{:else}
  {model.description}
{/if}
{#if model.hint}
  <HintTooltip hint={model.hint} />
{/if}

<style>
  .setting-link {
    padding: 0;
    background: none;
    border: none;
    color: var(--color-hint);
    font-size: inherit;
    text-decoration: underline;
    text-underline-offset: 2px;
    cursor: pointer;
  }

  .setting-link:hover {
    color: var(--color-hint-hover);
  }
</style>
