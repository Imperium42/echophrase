// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Model download events composable (singleton)
 *
 * Holds page-level state for the *single* download UI shared across both
 * transcription (voice) and transformation (grammar) categories. The same
 * Tauri events (`model-download-*`) are used regardless of category - we
 * route store updates by looking up the model's `category` in the registry.
 *
 * Why a singleton: the dialog must persist when modals close (eg user
 * minimises the picker, closes Settings). Mounting it at the page level
 * with module-scope state makes that automatic.
 */

import { writable, type Readable, type Writable } from 'svelte/store';
import { modelStore } from '#lib/stores/modelStore.ts';
import { transformModelStore } from '#lib/stores/transformModelStore.ts';
import { getModelById, type ModelCategory } from '#lib/types/models.ts';
import { translate } from '#lib/locales/index.ts';
import type { listen as tauriListen } from '@tauri-apps/api/event';

type TauriListen = typeof tauriListen;

export interface ModelDownloadState {
  /** Whether the download modal is visible (writable for bind:) */
  isModalOpen: Writable<boolean>;
  /** Whether a download is actively in progress */
  isDownloadActive: Readable<boolean>;
  /** Which category the *currently active* download/picker belongs to. */
  currentCategory: Readable<ModelCategory>;
  /** Download progress 0-100 */
  progress: Readable<number>;
  /** Download speed string (e.g., "5.2 MB/s") */
  speed: Readable<string>;
  /** Time remaining string (e.g., "2:30") */
  timeRemaining: Readable<string>;
  /** Time elapsed string */
  timeElapsed: Readable<string>;
  /** Status message from backend */
  status: Readable<string>;
}

export interface ModelDownloadActions {
  /** Open the download modal for a category (defaults to transcription). */
  openModal: (category?: ModelCategory) => void;
  /** Close the download modal (download continues in background) */
  closeModal: () => void;
  /** Setup Tauri event listeners - singleton, idempotent across calls. */
  setupListeners: (listen: TauriListen) => Promise<() => void>;
  /** Trigger glow effect callback */
  onDownloadComplete?: () => void;
}

export type ModelDownloadEvents = ModelDownloadState & ModelDownloadActions;

function createModelDownloadEvents(): ModelDownloadEvents {
  const isModalOpen = writable(false);
  const isDownloadActive = writable(false);
  const currentCategory = writable<ModelCategory>('transcription');
  const progress = writable(0);
  const speed = writable('');
  const timeRemaining = writable('');
  const timeElapsed = writable('');
  const status = writable('');

  let onDownloadCompleteCallback: (() => void) | undefined;
  let listenersInstalled = false;

  function openModal(category: ModelCategory = 'transcription') {
    currentCategory.set(category);
    isModalOpen.set(true);
  }

  function closeModal() {
    isModalOpen.set(false);
  }

  function resetProgress() {
    progress.set(0);
    speed.set('');
    timeRemaining.set('');
    timeElapsed.set('');
    status.set('');
  }

  /** Pick the right active-model store for a category. */
  function storeForCategory(category: ModelCategory) {
    return category === 'transformation' ? transformModelStore : modelStore;
  }

  /** Look up category for a model id; default transcription if unknown. */
  function categoryForModel(modelId: string | undefined): ModelCategory {
    if (!modelId) return 'transcription';
    const def = getModelById(modelId);
    return def?.category ?? 'transcription';
  }

  async function setupListeners(listen: typeof tauriListen): Promise<() => void> {
    // Singleton-style: ignore repeat calls. Returning a no-op cleanup keeps
    // the API stable for callers that always call cleanup on unmount.
    if (listenersInstalled) return () => {};
    listenersInstalled = true;

    const unlisteners: (() => void)[] = [];

    // Download started - derive category from the registry via model_id.
    unlisteners.push(
      await listen<{ model_id?: string }>('model-download-start', event => {
        const payload = event.payload;
        const cat = categoryForModel(payload?.model_id);
        currentCategory.set(cat);
        isModalOpen.set(true);
        isDownloadActive.set(true);
        progress.set(0);
      })
    );

    // Download progress
    unlisteners.push(
      await listen<{
        progress: number;
        speed?: string;
        timeRemaining?: string;
        timeElapsed?: string;
        status?: string;
      }>('model-download-progress', event => {
        const payload = event.payload;

        progress.set(payload.progress);
        speed.set(payload.speed || '');
        timeRemaining.set(payload.timeRemaining || '');
        timeElapsed.set(payload.timeElapsed || '');
        status.set(payload.status || '');
      })
    );

    // Download cancelled
    unlisteners.push(
      await listen('model-download-cancelled', () => {
        isDownloadActive.set(false);
        resetProgress();
      })
    );

    // Download complete - route store update + preload to the right category.
    unlisteners.push(
      await listen<string>('model-download-complete', async event => {
        const downloadedModelId = event.payload;
        const cat = categoryForModel(downloadedModelId);
        const store = storeForCategory(cat);

        // Don't close modal - let the component play its completion animation.
        isDownloadActive.set(false);
        progress.set(100);
        speed.set('');
        timeRemaining.set('');
        status.set(translate('modelDownload.complete'));

        await store.selectModel(downloadedModelId);
        store.markModelDownloaded(downloadedModelId);

        // Clear cache + preload - only meaningful for transcription today;
        // transform corrector lazy-loads on first call (preload is no-op).
        try {
          await store.clearCache();
          await store.preloadModel();
        } catch (preloadErr) {
          console.error('Failed to preload new model:', preloadErr);
        }

        if (onDownloadCompleteCallback) {
          onDownloadCompleteCallback();
        }
      })
    );

    // Model now exists - refresh whichever category just changed.
    unlisteners.push(
      await listen('model-now-exists', async () => {
        await modelStore.refreshDownloadedModels();
        await transformModelStore.refreshDownloadedModels();
      })
    );

    // Download error
    unlisteners.push(
      await listen('model-download-error', () => {
        isDownloadActive.set(false);
        // Don't close the modal - the dialog renders its own error state.
      })
    );

    return () => {
      unlisteners.forEach(unlisten => unlisten());
      listenersInstalled = false;
    };
  }

  return {
    isModalOpen,
    isDownloadActive: { subscribe: isDownloadActive.subscribe },
    currentCategory: { subscribe: currentCategory.subscribe },
    progress: { subscribe: progress.subscribe },
    speed: { subscribe: speed.subscribe },
    timeRemaining: { subscribe: timeRemaining.subscribe },
    timeElapsed: { subscribe: timeElapsed.subscribe },
    status: { subscribe: status.subscribe },
    openModal,
    closeModal,
    setupListeners,
    set onDownloadComplete(callback: (() => void) | undefined) {
      onDownloadCompleteCallback = callback;
    },
  };
}

/**
 * Singleton instance shared across the app. `+page.svelte` calls
 * `setupListeners` once; `SettingsModal` calls `openModal(category)` to
 * surface the picker. Any consumer can read the stores reactively.
 */
export const modelDownloadEvents = createModelDownloadEvents();

/** Backward-compat factory - returns the singleton. */
export function useModelDownloadEvents(): ModelDownloadEvents {
  return modelDownloadEvents;
}
