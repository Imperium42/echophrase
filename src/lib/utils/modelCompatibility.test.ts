// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, expect, it } from 'vitest';
import { getModelById, MODEL_REGISTRY, withPlatformSpecs } from '#lib/types/models.ts';
import { getGpuTooltip, isModelCompatible } from './modelCompatibility';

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

describe('specs on a Mac', () => {
  const onMac = MODEL_REGISTRY.map(m => withPlatformSpecs(m, true));

  it('never name a PC graphics card', () => {
    for (const { id, gpuRecommendation } of onMac) {
      expect(gpuRecommendation, id).not.toMatch(/RTX|GTX|GPU/);
    }
  });

  it('keep the Potato', () => {
    expect(onMac.find(m => m.id === 'parakeet-eou-120m')?.gpuRecommendation).toBe('Potato');
  });

  it('leave a PC alone', () => {
    const parakeet = getModelById('parakeet-tdt-0.6b-v3')!;
    expect(withPlatformSpecs(parakeet, false).gpuRecommendation).toBe('RTX 3060+');
  });

  it('explain the chip and do not check for video memory', () => {
    expect(getGpuTooltip('M1+', 'transcription', key => key)).toBe('models.gpuRecMacHint');
    expect(isModelCompatible(getModelById('qwen3-asr-0.6b')!, { vramMb: 1024 }, true, true)).toBe(
      true
    );
  });
});
