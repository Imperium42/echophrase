// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';

const getManagedInstall = vi.fn();
const check = vi.fn();
const mustInvoke = vi.fn();
const relaunch = vi.fn();

vi.mock('#lib/utils/managedInstall.ts', () => ({
  getManagedInstall: () => getManagedInstall(),
  isManagedInstall: async () => (await getManagedInstall()).managed,
}));
const getOsSupport = vi.fn();
vi.mock('#lib/utils/osSupport.ts', () => ({ getOsSupport: () => getOsSupport() }));
vi.mock('@tauri-apps/plugin-updater', () => ({ check: () => check() }));
vi.mock('@tauri-apps/plugin-process', () => ({ relaunch: () => relaunch() }));
vi.mock('#lib/ipc/invoke.ts', () => ({ mustInvoke: (command: string) => mustInvoke(command) }));

import {
  checkForUpdates,
  downloadAndInstall,
  managedUpgrade,
  isUpdateAvailable,
  endOfLife,
  showEndOfLifeModal,
} from './updater';

const SUPPORTED_OS = { endOfLife: false, osVersion: '27.0', minimumVersion: '14' };
const MACOS_13 = { endOfLife: true, osVersion: '13.6', minimumVersion: '14' };

beforeEach(() => {
  getOsSupport.mockReset();
  getOsSupport.mockResolvedValue(SUPPORTED_OS);
  localStorage.clear();
  endOfLife.set(null);
  showEndOfLifeModal.set(false);
});

describe('checkForUpdates on an end-of-life macOS', () => {
  beforeEach(() => {
    getManagedInstall.mockReset();
    getManagedInstall.mockResolvedValue({ managed: false, manager: null, upgradeCommand: null });
    check.mockReset();
    getOsSupport.mockResolvedValue(MACOS_13);
  });

  it('shows the end-of-life notice instead of offering the update', async () => {
    check.mockResolvedValue({ available: true, version: '2.0.0', body: 'Notes' });

    expect(await checkForUpdates(true)).toBe(false);
    expect(get(showEndOfLifeModal)).toBe(true);
    expect(get(endOfLife)).toEqual({ osVersion: '13.6', minimumVersion: '14' });
    expect(get(isUpdateAvailable)).toBe(false);
  });

  it('stops contacting the update server after the notice', async () => {
    check.mockResolvedValue({ available: true, version: '2.0.0' });
    await checkForUpdates(true);
    showEndOfLifeModal.set(false);

    expect(await checkForUpdates(false)).toBe(false);
    expect(check).toHaveBeenCalledTimes(1);
    expect(get(showEndOfLifeModal)).toBe(false);
  });

  it('keeps checking quietly while no newer release exists', async () => {
    check.mockResolvedValue(null);

    expect(await checkForUpdates(true)).toBe(false);
    expect(await checkForUpdates(true)).toBe(false);
    expect(check).toHaveBeenCalledTimes(2);
    expect(get(showEndOfLifeModal)).toBe(false);
  });

  it('never installs an update', async () => {
    check.mockResolvedValue({
      available: true,
      version: '2.0.0',
      download: vi.fn(),
      install: vi.fn(),
    });

    await downloadAndInstall();
    expect(check).not.toHaveBeenCalled();
  });

  it('checks as usual again once macOS is updated', async () => {
    check.mockResolvedValue({ available: true, version: '2.0.0' });
    await checkForUpdates(true);
    getOsSupport.mockResolvedValue(SUPPORTED_OS);

    expect(await checkForUpdates(true)).toBe(true);
    expect(get(endOfLife)).toBeNull();
    expect(get(isUpdateAvailable)).toBe(true);
  });
});

const BREW = {
  managed: true,
  manager: 'homebrew',
  upgradeCommand: 'brew upgrade --cask echophrase',
};

describe('checkForUpdates on a package-manager install', () => {
  beforeEach(() => {
    getManagedInstall.mockReset();
    check.mockReset();
    managedUpgrade.set(null);
  });

  it('reports a newer build and the upgrade command instead of "up to date"', async () => {
    getManagedInstall.mockResolvedValue(BREW);
    check.mockResolvedValue({ available: true, version: '0.9.7' });

    expect(await checkForUpdates(false)).toBe(true);
    expect(get(managedUpgrade)).toEqual({
      version: '0.9.7',
      command: 'brew upgrade --cask echophrase',
    });
  });

  it('only says up to date when the lookup confirms it', async () => {
    getManagedInstall.mockResolvedValue(BREW);
    check.mockResolvedValue(null);

    expect(await checkForUpdates(false)).toBe(false);
    expect(get(managedUpgrade)).toBeNull();
  });

  it('reports a failed lookup as a failure, never as "up to date"', async () => {
    getManagedInstall.mockResolvedValue(BREW);
    check.mockRejectedValue(new Error('offline'));

    expect(await checkForUpdates(false)).toBeNull();
  });

  it('does the same read-only lookup on the silent startup check and flags it available', async () => {
    getManagedInstall.mockResolvedValue(BREW);
    check.mockResolvedValue({ available: true, version: '1.4.0', body: 'Notes' });

    expect(await checkForUpdates(true)).toBe(true);
    expect(get(managedUpgrade)?.version).toBe('1.4.0');
    expect(get(isUpdateAvailable)).toBe(true);
  });
});

describe('downloadAndInstall', () => {
  const order: string[] = [];
  const step = (name: string) => async () => {
    order.push(name);
  };

  beforeEach(() => {
    order.length = 0;
    getManagedInstall.mockResolvedValue({ managed: false });
    check.mockResolvedValue({
      available: true,
      download: step('download'),
      install: step('install'),
    });
    relaunch.mockImplementation(step('relaunch'));
  });

  // On Windows install() ends the process, so nothing after it runs there.
  it('tells Rust before installing', async () => {
    mustInvoke.mockImplementation(async (command: string) => order.push(command));
    await downloadAndInstall();
    expect(order).toEqual(['download', 'prepare_for_update_install', 'install', 'relaunch']);
  });

  it('still installs when that fails', async () => {
    mustInvoke.mockRejectedValue(new Error('no such command'));
    await downloadAndInstall();
    expect(order).toEqual(['download', 'install', 'relaunch']);
  });
});
