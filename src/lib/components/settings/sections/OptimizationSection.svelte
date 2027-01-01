<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  /**
   * Optimization Section
   *
   * Memory-saving options. Currently one opt-in: unload the speech model after
   * N idle minutes. Off by default because the next recording has to reload the
   * model (about 7 s warm). Backed by `transcription::idle` in the Rust backend,
   * which re-reads these settings on every pass, so no restart is needed.
   */

  import { onMount } from 'svelte';
  import { SettingsSection, SettingToggle, SettingNumberInput, SettingRow } from '../primitives';
  import ConfirmModal from '../../ConfirmModal.svelte';
  import { Icon } from '#lib/icons/index.ts';
  import { mustInvoke } from '#lib/ipc/invoke.ts';
  import { platformCache } from '#lib/stores/platformCache.ts';
  import { revealLabelKey, revealModelFiles, type OldModelInfo } from '#lib/stores/modelUpdate.ts';
  import { getSettingsContext } from '../context';
  import { t } from '#lib/locales/index.ts';

  const { settings, updateSetting } = getSettingsContext();

  // Keep these in step with MIN/MAX_IDLE_UNLOAD_MINUTES in transcription/idle.rs.
  const MIN_MINUTES = 1;
  const MAX_MINUTES = 120;
  const DEFAULT_MINUTES = 10;

  const enabled = $derived($settings?.idle_unload_enabled ?? false);

  // Old model copies that a GPU version in use has replaced. Usually none, and
  // then nothing is shown.
  let oldModels = $state<OldModelInfo[]>([]);
  let deleting = $state<OldModelInfo | null>(null);
  const revealLabel = t(revealLabelKey(platformCache.platform));

  async function loadOldModels(): Promise<void> {
    try {
      oldModels = await mustInvoke<OldModelInfo[]>('get_old_models');
    } catch {
      oldModels = [];
    }
  }

  async function deleteOldModel(): Promise<void> {
    const target = deleting;
    deleting = null;
    if (!target) return;
    try {
      await mustInvoke('delete_old_model', { modelId: target.modelId });
    } catch (e) {
      console.error('[Optimization] Failed to delete old model:', e);
    }
    await loadOldModels();
  }

  function sizeLabel(mb: number): string {
    return mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${mb} MB`;
  }

  onMount(loadOldModels);
</script>

{#snippet afterLabel()}
  <SettingNumberInput
    value={$settings?.idle_unload_minutes}
    fallback={DEFAULT_MINUTES}
    min={MIN_MINUTES}
    max={MAX_MINUTES}
    prefix={t('optimization.idleUnloadPrefix')}
    suffix={t('optimization.idleUnloadSuffix')}
    disabled={!enabled}
    ariaLabel={t('optimization.idleUnloadMinutesAria')}
    oncommit={v => updateSetting('idle_unload_minutes', v)}
  />
{/snippet}

<SettingsSection id="optimization-section" title={t('optimization.title')} icon="optimization">
  <SettingToggle
    label={t('optimization.idleUnloadLabel')}
    hint={t('optimization.idleUnloadHint')}
    checked={enabled}
    onchange={v => updateSetting('idle_unload_enabled', v)}
    {afterLabel}
  />

  {#each oldModels as old (old.modelId)}
    <SettingRow
      label={t('optimization.oldModelLabel', { model: old.modelName })}
      hint={t('optimization.oldModelHint')}
    >
      <div class="old-model-actions">
        <span class="old-model-size">{sizeLabel(old.sizeMb)}</span>
        <button
          class="action-button icon-button"
          title={revealLabel}
          aria-label={revealLabel}
          onclick={() => revealModelFiles(old.modelId)}
        >
          <Icon name="folder" size={13} />
        </button>
        <button class="action-button danger" onclick={() => (deleting = old)}>
          {t('optimization.oldModelDelete')}
        </button>
      </div>
    </SettingRow>
  {/each}
</SettingsSection>

<ConfirmModal
  isOpen={deleting !== null}
  icon="warning"
  danger
  title={t('optimization.oldModelConfirmTitle')}
  message={t('optimization.oldModelConfirmMessage', {
    model: deleting?.modelName ?? '',
    size: sizeLabel(deleting?.sizeMb ?? 0),
  })}
  confirmText={t('optimization.oldModelDelete')}
  cancelText={t('common.cancel')}
  onConfirm={deleteOldModel}
  onCancel={() => (deleting = null)}
  onDismiss={() => (deleting = null)}
/>

<style>
  /* Same buttons as the custom model card (CustomModelCard.svelte). */
  .old-model-actions {
    display: flex;
    align-items: center;
    gap: 0.375rem;
  }

  .old-model-size {
    font-size: 0.6875rem;
    color: #a1a1aa;
    margin-right: 0.25rem;
    white-space: nowrap;
  }

  .action-button {
    padding: 0.3125rem 0.625rem;
    background: rgba(255, 255, 255, 0.06);
    border: none;
    border-radius: 0.25rem;
    font-size: 0.6875rem;
    color: #d4d4d8;
    cursor: pointer;
    transition: background 0.15s ease;
  }

  .action-button:hover {
    background: rgba(255, 255, 255, 0.1);
  }

  .action-button.icon-button {
    display: flex;
    align-items: center;
    padding: 0.3125rem 0.4375rem;
    color: #a1a1aa;
  }

  .action-button.danger {
    color: #f87171;
  }

  .action-button.danger:hover {
    background: rgba(248, 113, 113, 0.12);
  }
</style>
