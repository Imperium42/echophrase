// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, expect, it } from 'vitest';
import { getModelById } from '#lib/types/models.ts';
import { isModelCompatible } from './modelCompatibility';

describe('isModelCompatible', () => {
  const onSmallGpu = (id: string) => isModelCompatible(getModelById(id)!, { vramMb: 1024 }, true);

  it('offers models that also run on the CPU whatever the GPU', () => {
    expect(onSmallGpu('parakeet-eou-120m')).toBe(true);
    expect(onSmallGpu('cohere-transcribe-2-nano')).toBe(true);
  });

  it('still refuses models that need more video memory', () => {
    expect(onSmallGpu('qwen3-asr-0.6b')).toBe(false);
  });
});
