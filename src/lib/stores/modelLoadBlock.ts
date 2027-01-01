// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * The selected model was not loaded because the app closed unexpectedly while
 * loading it last time (Rust: `transcription/crash_guard.rs`). Asks what to do
 * instead of loading it again; "Try Again" is `retryBlockedModel()` in modelStore.
 */

import { get, writable } from 'svelte/store';
import { mustInvoke } from '#lib/ipc/invoke.ts';

/** Start of the error Rust returns; mirrors `crash_guard::BLOCKED_ERROR`. */
const BLOCKED_ERROR = 'MODEL_LOAD_BLOCKED';

/** Id of the model that is held back, or null. Outlives a closed prompt. */
export const blockedModelId = writable<string | null>(null);
export const showBlockedModelModal = writable(false);

export function isModelBlockedError(message: string): boolean {
  return message.includes(BLOCKED_ERROR);
}

export function reportBlockedModel(modelId: string): void {
  blockedModelId.set(modelId);
  showBlockedModelModal.set(true);
}

export function clearBlockedModel(): void {
  blockedModelId.set(null);
  showBlockedModelModal.set(false);
}

/**
 * Before anything that would need `modelId`: true, and shows the prompt again,
 * when it is held back. Brings the window up, since the record hotkey also works
 * while the app is in the tray.
 */
export function promptIfModelBlocked(modelId: string): boolean {
  if (get(blockedModelId) !== modelId) return false;
  showBlockedModelModal.set(true);
  mustInvoke('focus_main_window').catch(err =>
    console.warn('[ModelLoadBlock] could not show the window:', err)
  );
  return true;
}
