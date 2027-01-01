// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';

const mustInvoke = vi.fn();
const reloadModel = vi.fn();
// vi.mock factories are hoisted above the imports, so the store they share is too.
const { appUpdateOpen, models } = await vi.hoisted(async () => {
  const { writable } = await import('svelte/store');
  return {
    appUpdateOpen: writable(false),
    models: writable({ selectedModel: 'parakeet-tdt-0.6b-v3' }),
  };
});

vi.mock('#lib/ipc/invoke.ts', () => ({ mustInvoke: (...args: unknown[]) => mustInvoke(...args) }));
vi.mock('#lib/utils/appLog.ts', () => ({ appLog: vi.fn(), appWarn: vi.fn() }));
vi.mock('#lib/stores/modelStore.ts', () => ({
  modelStore: {
    subscribe: models.subscribe,
    reloadModel: () => reloadModel(),
  },
}));
vi.mock('#lib/stores/updater.ts', () => ({ showUpdateModal: appUpdateOpen }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

import {
  applyModelUpdate,
  checkForModelUpdate,
  dismissModelUpdate,
  modelUpdatePhase,
  pendingModelUpdate,
  resetModelUpdateForTests,
  showModelUpdateModal,
} from './modelUpdate';

const UPDATE = {
  id: 'parakeet-tdt-fast-decoder',
  modelId: 'parakeet-tdt-0.6b-v3',
  modelName: 'NVIDIA Parakeet-TDT 0.6B',
  sizeMb: 18,
};

describe('Model Update prompt', () => {
  beforeEach(() => {
    mustInvoke.mockReset();
    reloadModel.mockReset();
    appUpdateOpen.set(false);
    models.set({ selectedModel: 'parakeet-tdt-0.6b-v3' });
    resetModelUpdateForTests();
  });

  it('opens for the selected model when Rust reports an update', async () => {
    mustInvoke.mockResolvedValue(UPDATE);
    await checkForModelUpdate();

    expect(mustInvoke).toHaveBeenCalledWith('get_model_update', {
      modelId: 'parakeet-tdt-0.6b-v3',
    });
    expect(get(showModelUpdateModal)).toBe(true);
    expect(get(pendingModelUpdate)).toEqual(UPDATE);
  });

  it('stays closed when the model is up to date', async () => {
    mustInvoke.mockResolvedValue(null);
    await checkForModelUpdate();
    expect(get(showModelUpdateModal)).toBe(false);
  });

  it('does not open over the app update prompt', async () => {
    appUpdateOpen.set(true);
    mustInvoke.mockResolvedValue(UPDATE);
    await checkForModelUpdate();
    expect(get(showModelUpdateModal)).toBe(false);
  });

  it('"Later" holds for the rest of the session', async () => {
    mustInvoke.mockResolvedValue(UPDATE);
    await checkForModelUpdate();
    dismissModelUpdate();
    expect(get(showModelUpdateModal)).toBe(false);

    mustInvoke.mockClear();
    await checkForModelUpdate();
    expect(mustInvoke).not.toHaveBeenCalled();
    expect(get(showModelUpdateModal)).toBe(false);
  });

  it('"Later" for one model does not silence another', async () => {
    mustInvoke.mockResolvedValue(UPDATE);
    await checkForModelUpdate();
    dismissModelUpdate();

    models.set({ selectedModel: 'cohere-transcribe-2-nano' });
    const other = { ...UPDATE, id: 'cohere-nano-coreml', modelId: 'cohere-transcribe-2-nano' };
    mustInvoke.mockResolvedValue(other);
    await checkForModelUpdate();
    expect(get(showModelUpdateModal)).toBe(true);
    expect(get(pendingModelUpdate)).toEqual(other);
  });

  it('downloads, then reloads the model, then closes', async () => {
    mustInvoke.mockResolvedValue(UPDATE);
    await checkForModelUpdate();

    const order: string[] = [];
    mustInvoke.mockImplementation(async (command: string) => {
      order.push(command);
    });
    reloadModel.mockImplementation(async () => {
      order.push('reloadModel');
    });
    await applyModelUpdate();

    expect(order).toEqual(['apply_model_update', 'reloadModel']);
    expect(get(showModelUpdateModal)).toBe(false);
    expect(get(pendingModelUpdate)).toBeNull();
    expect(get(modelUpdatePhase)).toBe('idle');
  });

  it('a failed download keeps the model as it was and shows the failure', async () => {
    mustInvoke.mockResolvedValue(UPDATE);
    await checkForModelUpdate();

    mustInvoke.mockRejectedValue(new Error('offline'));
    await applyModelUpdate();

    expect(reloadModel).not.toHaveBeenCalled();
    expect(get(modelUpdatePhase)).toBe('failed');
    expect(get(showModelUpdateModal)).toBe(true);
  });
});
