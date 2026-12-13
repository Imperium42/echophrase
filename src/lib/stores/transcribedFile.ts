// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { writable } from 'svelte/store';

/**
 * Name of the file behind the transcript in the preview bubble, shown above
 * it. Null for dictation: recording start clears it.
 */
export const transcribedFileName = writable<string | null>(null);

/** Last path segment, either slash style. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** Splits `name` into stem and `.ext` so the stem can truncate alone. */
export function splitExtension(name: string): { stem: string; ext: string } {
  const dot = name.lastIndexOf('.');
  if (dot <= 0) return { stem: name, ext: '' };
  return { stem: name.slice(0, dot), ext: name.slice(dot) };
}
