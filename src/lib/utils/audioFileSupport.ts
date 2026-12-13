// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { invoke } from '@tauri-apps/api/core';

/** What the backend accepts for file transcription (`get_audio_file_support`). */
export interface AudioFileSupport {
  /** Lowercase extensions without the dot, eg `mp3`. */
  extensions: string[];
  /** Longest file the backend decodes, in seconds. */
  max_seconds: number;
}

let cached: Promise<AudioFileSupport> | null = null;

/** Fetch once per session; the list is the backend's single source of truth. */
export function getAudioFileSupport(): Promise<AudioFileSupport> {
  cached ??= invoke<AudioFileSupport>('get_audio_file_support').catch((e: unknown) => {
    cached = null; // allow a retry on the next call
    throw e;
  });
  return cached;
}

export type FileCheck =
  { ok: true; path: string } | { ok: false; reason: 'none' | 'multiple' | 'unsupported' };

/** Lowercase extension of a path without the dot ('' when there is none). */
export function fileExtension(path: string): string {
  const name = path.split(/[\\/]/).pop() ?? '';
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : '';
}

/** Validate dropped/picked paths: exactly one file with a supported extension. */
export function checkFilePaths(paths: string[], extensions: string[]): FileCheck {
  if (paths.length === 0) return { ok: false, reason: 'none' };
  if (paths.length > 1) return { ok: false, reason: 'multiple' };
  const path = paths[0];
  if (!extensions.includes(fileExtension(path))) return { ok: false, reason: 'unsupported' };
  return { ok: true, path };
}
