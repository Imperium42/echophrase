// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

const mustInvoke = vi.fn();
vi.mock('#lib/ipc/invoke.ts', () => ({ mustInvoke: (...args: unknown[]) => mustInvoke(...args) }));
vi.mock('#lib/ipc/settings.ts', () => ({ getSettings: vi.fn(), updateSetting: vi.fn() }));
vi.mock('#lib/utils/appLog.ts', () => ({ appLog: vi.fn(), appWarn: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

import {
  blockedModelId,
  clearBlockedModel,
  promptIfModelBlocked,
  showBlockedModelModal,
} from './modelLoadBlock';
import { modelStore, retryBlockedModel } from './modelStore';

const SELECTED = modelStore.getSelectedModel();
/** What `preload_whisper_model` rejects with (Rust: `crash_guard::BLOCKED_ERROR`). */
const BLOCKED = 'MODEL_LOAD_BLOCKED';

describe('a model that closed the app last time', () => {
  beforeEach(() => {
    mustInvoke.mockReset();
    clearBlockedModel();
  });

  const startWithBlockedModel = async () => {
    mustInvoke.mockRejectedValue(BLOCKED);
    await modelStore.preloadModel().catch(() => {});
  };

  it('is asked about instead of loaded', async () => {
    await startWithBlockedModel();
    expect(get(showBlockedModelModal)).toBe(true);
    expect(get(blockedModelId)).toBe(SELECTED);
    expect(get(modelStore).isPreloading).toBe(false);
  });

  it('any other load failure does not ask', async () => {
    mustInvoke.mockRejectedValue(new Error('file missing'));
    await modelStore.preloadModel().catch(() => {});
    expect(get(showBlockedModelModal)).toBe(false);
  });

  it('Record asks again after the prompt was closed, but only for that model', async () => {
    await startWithBlockedModel();
    showBlockedModelModal.set(false);
    expect(promptIfModelBlocked('some-other-model')).toBe(false);
    expect(get(showBlockedModelModal)).toBe(false);
    expect(mustInvoke).not.toHaveBeenCalledWith('focus_main_window');
    expect(promptIfModelBlocked(SELECTED)).toBe(true);
    expect(get(showBlockedModelModal)).toBe(true);
    // The hotkey works from the tray, where the prompt would not be seen.
    expect(mustInvoke).toHaveBeenCalledWith('focus_main_window');
  });

  it('Try Again lifts the block first, then loads', async () => {
    await startWithBlockedModel();
    mustInvoke.mockReset();
    mustInvoke.mockResolvedValue(undefined);
    await retryBlockedModel();
    expect(mustInvoke.mock.calls.map(([command]) => command)).toEqual([
      'allow_blocked_model',
      'unload_model',
      'preload_whisper_model',
    ]);
    expect(get(showBlockedModelModal)).toBe(false);
    expect(promptIfModelBlocked(SELECTED)).toBe(false);
  });
});
