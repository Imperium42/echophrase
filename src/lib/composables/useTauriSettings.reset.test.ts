// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const tauri = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: tauri.invoke }));

import { defaultSettings } from '#lib/types/settings.ts';
import { useTauriSettings } from './useTauriSettings';

describe('resetToDefaults', () => {
  beforeEach(() => {
    window.__TAURI_INTERNALS__ = {};
    tauri.invoke.mockReset().mockResolvedValue({});
  });
  afterEach(() => {
    delete window.__TAURI_INTERNALS__;
  });

  it('goes back to detecting the spoken language, not to English', async () => {
    const settings = useTauriSettings();
    await settings.loadSettings();
    await settings.resetToDefaults();

    const saved = tauri.invoke.mock.calls.find(([command]) => command === 'save_settings');
    expect(saved?.[1].settings.language).toBe('auto');
    expect(saved?.[1].settings.language).toBe(defaultSettings.language);
  });
});
