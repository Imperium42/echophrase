// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, expect, it } from 'vitest';
import { getModelById, MODEL_REGISTRY, withPlatformSpecs } from '#lib/types/models.ts';
import {
  coversLanguages,
  getGpuTooltip,
  isCpuSlowFor,
  isModelCompatible,
  missingLanguages,
} from './modelCompatibility';
import { readFileSync } from 'node:fs';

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

describe('isCpuSlowFor', () => {
  const nano = getModelById('cohere-transcribe-2-nano')!;

  it('warns below the minimum core count only', () => {
    expect(isCpuSlowFor(nano, 2)).toBe(true);
    expect(isCpuSlowFor(nano, 4)).toBe(false);
  });

  it('makes no claim for an unknown CPU or a model without a minimum', () => {
    expect(isCpuSlowFor(nano, null)).toBe(false);
    expect(isCpuSlowFor(getModelById('parakeet-tdt-0.6b-v3')!, 1)).toBe(false);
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

describe('language coverage', () => {
  const model = (id: string) => getModelById(id)!;

  it('names the chosen languages a model lacks', () => {
    expect(missingLanguages(model('parakeet-tdt-0.6b-v3'), ['en', 'ja', 'zh'])).toEqual([
      'ja',
      'zh',
    ]);
    expect(missingLanguages(model('cohere-transcribe-2-nano'), ['en', 'ja', 'zh'])).toEqual([]);
    expect(missingLanguages(model('cohere-transcribe-2-nano'), ['yue'])).toEqual(['yue']);
  });

  it('compares the language, not the region', () => {
    expect(coversLanguages(model('qwen3-asr-0.6b'), ['zh-TW', 'en-US'])).toBe(true);
  });

  it('covers anything when no language is chosen', () => {
    for (const m of MODEL_REGISTRY) expect(coversLanguages(m, []), m.id).toBe(true);
  });

  it('makes no claim about a model whose languages are not known', () => {
    expect(model('custom').languageCodes).toBeUndefined();
    expect(coversLanguages(model('custom'), ['ja'])).toBe(true);
  });

  // The backend picks the model from its own lists (first run, Recommended badge); the
  // Settings warning and the picker's filter use `languageCodes`. They must say the same.
  it('matches the lists the backend recommends from', () => {
    const rust = readFileSync('src-tauri/src/model_detection/languages.rs', 'utf8');
    const list = (name: string) => {
      const body = rust.match(new RegExp(`pub const ${name}: &\\[&str\\] = &\\[([^;]*)\\];`));
      expect(body, name).not.toBeNull();
      return [...body![1].matchAll(/"([a-z]+)"/g)].map(match => match[1]).sort();
    };
    const lists: Record<string, string> = {
      'parakeet-tdt-0.6b-v3': 'PARAKEET_TDT',
      'parakeet-eou-120m': 'PARAKEET_EOU',
      'qwen3-asr-0.6b': 'QWEN3_ASR',
      'cohere-transcribe-2-nano': 'COHERE_NANO',
    };
    for (const [id, name] of Object.entries(lists)) {
      expect([...model(id).languageCodes!].sort(), id).toEqual(list(name));
    }
    const voiceModels = MODEL_REGISTRY.filter(m => m.languageCodes).map(m => m.id);
    expect(voiceModels.sort()).toEqual(Object.keys(lists).sort());
  });

  it('only lists languages Qwen3-ASR can be told', () => {
    const rust = readFileSync('src-tauri/src/transcription/qwen3_asr/mod.rs', 'utf8');
    for (const code of model('qwen3-asr-0.6b').languageCodes!) {
      expect(rust, code).toMatch(new RegExp(`"${code}"[^\\n]*=> "`));
    }
  });
});
