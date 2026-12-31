// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Which words of a text a rewrite removed or replaced.
 *
 * Used to show what a text rule did: the original with the words that did not
 * survive marked. Case and punctuation around a word are ignored, so a comma
 * that moved or a letter that got capitalized is not a change.
 */

export interface DiffSegment {
  text: string;
  /** True for words that are gone or replaced in the rewritten text. */
  changed: boolean;
}

export interface WordDiff {
  /** `before`, cut into runs of kept and changed text. Joined, they give `before` back. */
  segments: DiffSegment[];
  /** How many separate places changed (a run of changed words counts once). */
  count: number;
}

/** Above this many words the comparison is skipped: too slow, and nobody reads it. */
export const MAX_DIFF_WORDS = 1500;

function normalize(word: string): string {
  const bare = word.toLowerCase().replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '');
  return bare || word;
}

export function diffChangedWords(before: string, after: string): WordDiff {
  // Words and the spaces between them, alternating; odd indexes are spaces.
  const parts = before.split(/(\s+)/);
  const words = parts.filter((_, i) => i % 2 === 0);
  const beforeWords = words.map(normalize);
  const afterWords = after.split(/\s+/).filter(Boolean).map(normalize);

  if (beforeWords.length > MAX_DIFF_WORDS || afterWords.length > MAX_DIFF_WORDS) {
    return { segments: [{ text: before, changed: false }], count: 0 };
  }

  // Longest common subsequence: lcs[i][j] for beforeWords[i..] and afterWords[j..].
  const rows = beforeWords.length + 1;
  const cols = afterWords.length + 1;
  const lcs = new Uint16Array(rows * cols);
  for (let i = rows - 2; i >= 0; i--) {
    for (let j = cols - 2; j >= 0; j--) {
      lcs[i * cols + j] =
        beforeWords[i] === afterWords[j]
          ? lcs[(i + 1) * cols + j + 1] + 1
          : Math.max(lcs[(i + 1) * cols + j], lcs[i * cols + j + 1]);
    }
  }

  const kept = new Array<boolean>(beforeWords.length).fill(false);
  for (let i = 0, j = 0; i < beforeWords.length && j < afterWords.length;) {
    if (beforeWords[i] === afterWords[j]) {
      kept[i] = true;
      i++;
      j++;
    } else if (lcs[(i + 1) * cols + j] >= lcs[i * cols + j + 1]) {
      i++;
    } else {
      j++;
    }
  }

  const segments: DiffSegment[] = [];
  let count = 0;
  const push = (text: string, changed: boolean) => {
    if (!text) return;
    const last = segments[segments.length - 1];
    if (last && last.changed === changed) {
      last.text += text;
      return;
    }
    if (changed) count++;
    segments.push({ text, changed });
  };
  parts.forEach((part, index) => {
    if (index % 2 === 0) {
      push(part, part !== '' && !kept[index / 2]);
      return;
    }
    // A space belongs to a changed run only between two changed words.
    const bothChanged = !kept[(index - 1) / 2] && !kept[(index + 1) / 2];
    const nextIsWord = parts[index + 1] !== '' && parts[index + 1] !== undefined;
    push(part, bothChanged && nextIsWord && parts[index - 1] !== '');
  });

  return { segments, count };
}
