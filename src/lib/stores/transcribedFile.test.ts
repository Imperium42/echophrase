// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, expect, it } from 'vitest';
import { baseName, splitExtension } from './transcribedFile.ts';

describe('transcribedFile helpers', () => {
  it('takes the last segment for both slash styles', () => {
    expect(baseName('C:\\a\\b\\talk.mp3')).toBe('talk.mp3');
    expect(baseName('/home/u/talk.final.m4a')).toBe('talk.final.m4a');
  });

  it('splits on the last dot and leaves dotfiles whole', () => {
    expect(splitExtension('talk.final.m4a')).toEqual({ stem: 'talk.final', ext: '.m4a' });
    expect(splitExtension('.hidden')).toEqual({ stem: '.hidden', ext: '' });
    expect(splitExtension('noext')).toEqual({ stem: 'noext', ext: '' });
  });
});
