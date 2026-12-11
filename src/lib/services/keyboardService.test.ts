// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect, vi, beforeEach } from 'vitest';

const held = new Set<string>();
const plugin = {
  register: vi.fn(async (accelerator: string) => {
    if (held.has(accelerator)) throw new Error('HotKey already registered');
    held.add(accelerator);
  }),
  unregister: vi.fn(async (accelerator: string) => {
    held.delete(accelerator);
  }),
  unregisterAll: vi.fn(async () => held.clear()),
};
vi.mock('@tauri-apps/plugin-global-shortcut', () => plugin);
vi.mock('#lib/ipc/invoke.ts', () => ({ mustInvoke: vi.fn() }));

/** Handlers the service registered with Tauri's `listen`, by event name. */
const listeners = new Map<string, (event: { payload: unknown }) => void>();
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (name: string, handler: (event: { payload: unknown }) => void) => {
    listeners.set(name, handler);
    return () => listeners.delete(name);
  }),
}));

const service = await import('./keyboardService');

describe('isShortcutAvailable (the hotkey recorder checks before accepting a combo)', () => {
  beforeEach(async () => {
    await service.cleanup();
    held.clear();
    vi.clearAllMocks();
    await service.init();
  });

  it('is true for a free combo and does not keep it registered', async () => {
    expect(await service.isShortcutAvailable('ctrl+shift+k')).toBe(true);
    expect(held.has('CommandOrControl+Shift+K')).toBe(false);
  });

  it('is false when another app holds the combo', async () => {
    held.add('CommandOrControl+Shift+Space');
    expect(await service.isShortcutAvailable('ctrl+shift+space')).toBe(false);
  });

  it('is true for our own active hotkey (re-picking the same combo)', async () => {
    await service.registerShortcut('shift+z', () => {});
    expect(await service.isShortcutAvailable('shift+z')).toBe(true);
    expect(held.has('Shift+Z')).toBe(true); // still ours, not torn down by the probe
  });
});

describe('registerShortcut retry (a stale hold from a just-exited instance)', () => {
  beforeEach(async () => {
    await service.cleanup();
    held.clear();
    vi.clearAllMocks();
    await service.init();
  });

  it('frees only its own accelerator, keeping shortcuts Rust owns (eg global Esc)', async () => {
    vi.useFakeTimers();
    try {
      held.add('Escape');
      held.add('CommandOrControl+Shift+J');
      const pending = service.registerShortcut('ctrl+shift+j', () => {});
      await vi.runAllTimersAsync();
      expect(await pending).toBe(true);
      expect(held.has('Escape')).toBe(true);
      expect(plugin.unregisterAll).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('fast key release from Rust (Windows: the plugin event can be 50 ms late)', () => {
  type PluginHandler = (event: { shortcut: string; id: number; state: string }) => void;
  const pluginHandler = () => (plugin.register.mock.calls.at(-1) as unknown[])[1] as PluginHandler;
  const fastRelease = (id: number) => listeners.get('hotkey-released')!({ payload: id });

  beforeEach(async () => {
    await service.cleanup();
    held.clear();
    vi.clearAllMocks();
    await service.init();
  });

  it('calls the release handler for the shortcut that was pressed', async () => {
    const onRelease = vi.fn();
    await service.registerShortcut('f9', () => {}, undefined, onRelease);
    pluginHandler()({ shortcut: 'F9', id: 7, state: 'Pressed' });

    fastRelease(7);
    expect(onRelease).toHaveBeenCalledTimes(1);
  });

  it('ignores the release of another shortcut (eg the global Esc cancel)', async () => {
    const onRelease = vi.fn();
    await service.registerShortcut('f9', () => {}, undefined, onRelease);
    pluginHandler()({ shortcut: 'F9', id: 7, state: 'Pressed' });

    fastRelease(99);
    expect(onRelease).not.toHaveBeenCalled();
  });

  it('ignores a release before any press of our shortcut', async () => {
    const onRelease = vi.fn();
    await service.registerShortcut('f9', () => {}, undefined, onRelease);

    fastRelease(7);
    expect(onRelease).not.toHaveBeenCalled();
  });
});
