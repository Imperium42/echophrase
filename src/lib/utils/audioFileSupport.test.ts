// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { checkFilePaths, fileExtension } from './audioFileSupport.ts';

const EXTS = ['wav', 'mp3', 'mp4'];

describe('fileExtension', () => {
  it('lowercases and handles both separators', () => {
    expect(fileExtension('C:\\clips\\Talk.MP3')).toBe('mp3');
    expect(fileExtension('/home/me/a.b/demo.Mp4')).toBe('mp4');
  });

  it('returns empty for no extension or a dotfile', () => {
    expect(fileExtension('/tmp/noext')).toBe('');
    expect(fileExtension('/tmp/.mp3')).toBe('');
  });
});

describe('checkFilePaths', () => {
  it('accepts one supported file', () => {
    expect(checkFilePaths(['C:/a/talk.MP3'], EXTS)).toEqual({ ok: true, path: 'C:/a/talk.MP3' });
  });

  it('rejects several files at once', () => {
    expect(checkFilePaths(['a.mp3', 'b.mp3'], EXTS)).toEqual({ ok: false, reason: 'multiple' });
  });

  it('rejects unsupported types and empty drops', () => {
    expect(checkFilePaths(['CLAUDE.md'], EXTS)).toEqual({ ok: false, reason: 'unsupported' });
    expect(checkFilePaths([], EXTS)).toEqual({ ok: false, reason: 'none' });
  });
});
