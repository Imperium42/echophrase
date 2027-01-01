// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Model Update: a file added to a model the user already has (Rust:
 * `models/updates.rs`). Offered once per app start, after the model has loaded.
 * Accepting downloads only the missing file and reloads the model; the app is
 * never restarted.
 */

import { writable, get } from 'svelte/store';
import { mustInvoke } from '#lib/ipc/invoke.ts';
import { appLog, appWarn } from '#lib/utils/appLog.ts';
import { modelStore } from '#lib/stores/modelStore.ts';
import { showUpdateModal } from '#lib/stores/updater.ts';

/** Mirrors Rust `ModelUpdateInfo`. */
export interface ModelUpdateInfo {
  /** Notes live under the locale key `modelUpdate.notes.<id>`. */
  id: string;
  modelId: string;
  modelName: string;
  sizeMb: number;
  /** The update adds a second copy of the model and keeps the first. */
  keepsOriginal: boolean;
}

/** Mirrors Rust `OldModelInfo`: a copy of a model the GPU variant replaced. */
export interface OldModelInfo {
  modelId: string;
  modelName: string;
  sizeMb: number;
}

/** OS-appropriate wording for "show in the file manager". */
export function revealLabelKey(platform: string | null | undefined): string {
  if (platform === 'macos') return 'modelUpdate.showCurrentFinder';
  if (platform === 'linux') return 'modelUpdate.showCurrentFiles';
  return 'modelUpdate.showCurrentExplorer';
}

export async function revealModelFiles(modelId: string): Promise<void> {
  try {
    await mustInvoke('reveal_model_files', { modelId });
  } catch (err) {
    appWarn(`[ModelUpdate] could not show ${modelId}: ${err}`);
  }
}

export type ModelUpdatePhase = 'idle' | 'downloading' | 'reloading' | 'failed';

export const pendingModelUpdate = writable<ModelUpdateInfo | null>(null);
export const showModelUpdateModal = writable(false);
export const modelUpdatePhase = writable<ModelUpdatePhase>('idle');
/** 0-100 while `modelUpdatePhase` is 'downloading'. */
export const modelUpdateProgress = writable(0);

/** Models the user said "Later" for. Holds until the next app start. */
const dismissedModels = new Set<string>();

/** Test hook: forget a "Later" from an earlier test. */
export function resetModelUpdateForTests(): void {
  dismissedModels.clear();
  pendingModelUpdate.set(null);
  showModelUpdateModal.set(false);
  modelUpdatePhase.set('idle');
  modelUpdateProgress.set(0);
}

/**
 * Ask Rust whether the selected model has an update and open the prompt if so.
 * Stays quiet while the app's own update prompt is open (that one restarts the
 * app; this one is offered again on the next start).
 */
export async function checkForModelUpdate(): Promise<void> {
  const modelId = get(modelStore).selectedModel;
  if (dismissedModels.has(modelId) || get(modelUpdatePhase) !== 'idle') return;
  try {
    const info = await mustInvoke<ModelUpdateInfo | null>('get_model_update', { modelId });
    pendingModelUpdate.set(info);
    if (info && !get(showUpdateModal)) showModelUpdateModal.set(true);
  } catch (err) {
    appWarn(`[ModelUpdate] check failed: ${err}`);
  }
}

export function dismissModelUpdate(): void {
  // Closing the prompt mid-download does not stop the download.
  if (get(modelUpdatePhase) === 'idle' || get(modelUpdatePhase) === 'failed') {
    const info = get(pendingModelUpdate);
    if (info) dismissedModels.add(info.modelId);
    modelUpdatePhase.set('idle');
  }
  showModelUpdateModal.set(false);
}

/** Download the missing file(s), then reload the model so it uses them. */
export async function applyModelUpdate(): Promise<void> {
  const info = get(pendingModelUpdate);
  if (!info || get(modelUpdatePhase) === 'downloading' || get(modelUpdatePhase) === 'reloading') {
    return;
  }

  modelUpdateProgress.set(0);
  modelUpdatePhase.set('downloading');
  let stopListening: (() => void) | null = null;
  try {
    const { listen } = await import('@tauri-apps/api/event');
    stopListening = await listen<{ progress: number }>('model-download-progress', event => {
      modelUpdateProgress.set(Math.round(event.payload.progress));
    });
    await mustInvoke('apply_model_update', { modelId: info.modelId });

    modelUpdatePhase.set('reloading');
    // The normal preload would find the model already loaded and do nothing.
    await modelStore.reloadModel();
    // An update can move the model to the GPU: the badge must say so right away.
    const { executionProviderStore } = await import('#lib/stores/executionProvider.ts');
    await executionProviderStore.refresh(info.modelId);

    appLog(`[ModelUpdate] ${info.id} applied to ${info.modelId}`);
    pendingModelUpdate.set(null);
    modelUpdatePhase.set('idle');
    showModelUpdateModal.set(false);
  } catch (err) {
    appWarn(`[ModelUpdate] ${info.id} failed: ${err}`);
    modelUpdatePhase.set('failed');
  } finally {
    stopListening?.();
  }
}
