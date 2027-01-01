// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { writable } from 'svelte/store';
import type { DiffSegment } from '#lib/utils/wordDiff.ts';

/** Which left-chip is currently hovered, driving right-side content. */
export interface RightProjection {
  /** Label to show as the bubble header (e.g. "Raw Transcript", "Transformed"). */
  label: string;
  /** Body text to display and copy on click. */
  text: string;
  /** `text` cut into runs, with the words a text rule changed marked. Shown in place of `text`. */
  segments?: DiffSegment[];
}

export const rightProjection = writable<RightProjection | null>(null);
