// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Realtime transcription preview composable
 * Handles live preview with word-by-word animation and pagination
 */

import { writable, type Readable, get } from 'svelte/store';
import {
  applyFillerWordSetting,
  convertNumberWordsToDigits,
  convertSpokenPunctuation,
  fixBrandName,
} from './useTranscriptFormatter';
import { applyEnglishSpellingSetting } from '#lib/utils/britishSpelling.ts';

/** The settings subset the live preview formats with. */
interface PreviewFormatSettings {
  model?: string;
  remove_filler_words?: boolean;
  use_numeric_digits?: boolean;
  convert_spoken_punctuation?: boolean;
  english_spelling?: string;
  spoken_languages?: string[];
}

const WORDS_PER_PAGE = 30;
/** How long a final result stays up before fading. */
const FINAL_LINGER_MS = 10000;

/**
 * Splits text into display units of one word each, keeping the punctuation and
 * spacing that follow it, so `units.join('')` gives the text back. Uses
 * Intl.Segmenter so Chinese (no spaces between words) pages too.
 */
export function splitWordUnits(text: string): string[] {
  const trimmed = text.trim();
  if (!trimmed) return [];
  try {
    const units: string[] = [];
    const seg = new Intl.Segmenter(undefined, { granularity: 'word' });
    for (const part of seg.segment(trimmed)) {
      if (part.isWordLike || units.length === 0) units.push(part.segment);
      else units[units.length - 1] += part.segment;
    }
    return units;
  } catch {
    return trimmed.split(/(?<=\s)(?=\S)/);
  }
}

/** Joins a page of units back into text. */
function joinUnits(units: string[]): string {
  return units.join('').trim();
}

export interface RealtimePreviewState {
  /** The current page of text to display */
  text: Readable<string>;
  /** Whether the preview is visible */
  isVisible: Readable<boolean>;
  /** Whether the preview is fading out */
  isFading: Readable<boolean>;
  /** Current page index (0-based) */
  pageIndex: Readable<number>;
  /** Whether currently showing original text before transform */
  isShowingOriginal: Readable<boolean>;
  /** Whether transform animation is in progress (blur/fade) */
  isTransforming: Readable<boolean>;
  /** True when the current segment is the backend's silence sentinel
   * (near-silent audio or a known ASR hallucination on silence). The
   * consuming component renders a dedicated "no sound detected" message
   * instead of the raw sentinel text. */
  isSilenceResult: Readable<boolean>;
  /** The whole processed transcript, not just the shown page. */
  fullText: Readable<string>;
  /** True when the final result has more words than the shown page. It then
   * stays up until the next recording instead of fading after 10s. */
  hasMore: Readable<boolean>;
}

export interface TransformInfo {
  isTransformed?: boolean;
  isOriginalBeforeTransform?: boolean;
  originalText?: string;
  /** Set by the caller when `segmentText` is the backend's silence sentinel. */
  isSilence?: boolean;
}

export interface RealtimePreviewActions {
  /** Handle an incoming transcription segment */
  handleSegment: (
    text: string,
    isFinal: boolean,
    settings: PreviewFormatSettings | null,
    transformInfo?: TransformInfo
  ) => void;
  /** Reset preview state (call when starting new recording) */
  reset: () => void;
  /** Start the normal fade-out now instead of after the 10s linger (eg the
   * user hovered Copy Last to see history). No-op when nothing is shown. */
  fadeOutNow: () => void;
  /** Pause the fade-out timer (eg while the bubble is hovered or expanded). */
  holdFade: () => void;
  /** Re-arm the fade-out timer paused by {@link holdFade}. */
  releaseFade: () => void;
  /** Cleanup timeouts (call in onDestroy) */
  cleanup: () => void;
}

export type RealtimePreview = RealtimePreviewState & RealtimePreviewActions;

/**
 * Creates a realtime preview controller for live transcription display
 *
 * @example
 * ```svelte
 * <script>
 *   const preview = useRealtimePreview();
 *
 *   // In event listener
 *   preview.handleSegment(text, isFinal, $tauriSettings);
 *
 *   // When starting new recording
 *   preview.reset();
 * </script>
 *
 * {#if $preview.isVisible}
 *   <div class:opacity-0={$preview.isFading}>
 *     {$preview.text}
 *   </div>
 * {/if}
 * ```
 */
export function useRealtimePreview(): RealtimePreview {
  const text = writable('');
  const isVisible = writable(false);
  const isFading = writable(false);
  const pageIndex = writable(0);
  const isShowingOriginal = writable(false);
  const isTransforming = writable(false);
  const isSilenceResult = writable(false);
  const fullText = writable('');
  const hasMore = writable(false);
  let finalShown = false;
  let fadeHeld = false;

  let fadeTimeout: ReturnType<typeof setTimeout> | null = null;
  let pageLinger: ReturnType<typeof setTimeout> | null = null;
  let transformTimeout: ReturnType<typeof setTimeout> | null = null;
  let isPaginating = false;

  function clearTimeouts() {
    if (fadeTimeout) {
      clearTimeout(fadeTimeout);
      fadeTimeout = null;
    }
    if (pageLinger) {
      clearTimeout(pageLinger);
      pageLinger = null;
    }
    if (transformTimeout) {
      clearTimeout(transformTimeout);
      transformTimeout = null;
    }
  }

  function handleSegment(
    segmentText: string,
    isFinal: boolean,
    settings: PreviewFormatSettings | null,
    transformInfo?: TransformInfo
  ): void {
    // Clear any existing fade timeout
    if (fadeTimeout) {
      clearTimeout(fadeTimeout);
      fadeTimeout = null;
    }

    // Handle transform animation states
    if (transformInfo?.isOriginalBeforeTransform) {
      // Showing original text - set the flag
      isShowingOriginal.set(true);
      isTransforming.set(false);
    } else if (transformInfo?.isTransformed) {
      // Transform is happening - trigger animation
      isTransforming.set(true);
      // After animation completes, clear flags
      transformTimeout = setTimeout(() => {
        isShowingOriginal.set(false);
        isTransforming.set(false);
      }, 600); // Animation duration
    } else {
      // Normal text, no transform
      isShowingOriginal.set(false);
      isTransforming.set(false);
    }

    isSilenceResult.set(transformInfo?.isSilence === true);

    // Apply the same text transformations as final output. Skipped for the
    // silence sentinel - filler-word/digit cleanup has nothing to do there,
    // and the consuming component renders its own message for this case
    // instead of `text` anyway.
    let processedText = segmentText;

    if (!transformInfo?.isSilence) {
      // Apply filler word removal if enabled (default: true)
      processedText = applyFillerWordSetting(processedText, settings);

      // Always spell the app's name right ("Echo phrase" -> "Echophrase")
      processedText = fixBrandName(processedText);

      // Spoken "question mark" / "exclamation mark" -> ? / ! (default: true)
      if (settings?.convert_spoken_punctuation !== false) {
        processedText = convertSpokenPunctuation(processedText);
      }

      // UK spelling if chosen (default: US, which leaves the text alone)
      processedText = applyEnglishSpellingSetting(processedText, settings);

      // Apply number-to-digit conversion if enabled
      if (settings?.use_numeric_digits === true) {
        processedText = convertNumberWordsToDigits(processedText);
      }
    }

    fullText.set(transformInfo?.isSilence ? '' : processedText.trim());

    // Pagination logic: show current page of words
    const allWords = splitWordUnits(processedText);
    const currentPageIndex = get(pageIndex);
    const pageStart = currentPageIndex * WORDS_PER_PAGE;
    const pageEnd = pageStart + WORDS_PER_PAGE;
    const currentPageWords = allWords.slice(pageStart, pageEnd);

    // Always update displayed text for current page (unless mid-fade)
    const currentIsFading = get(isFading);
    if (!currentIsFading) {
      text.set(joinUnits(currentPageWords));
    }

    // Check if we need to paginate (current page is full and more words exist)
    if (allWords.length > pageEnd && !isPaginating) {
      // Start pagination: linger, fade out, advance page
      isPaginating = true;

      // Cancel any existing linger timeout
      if (pageLinger) clearTimeout(pageLinger);

      pageLinger = setTimeout(() => {
        // Fade out
        isFading.set(true);

        setTimeout(() => {
          // Advance to next page
          pageIndex.update(n => n + 1);
          isFading.set(false);
          isPaginating = false;

          // Update display with new page
          const newPageIndex = get(pageIndex);
          const newPageStart = newPageIndex * WORDS_PER_PAGE;
          const newPageWords = allWords.slice(newPageStart, newPageStart + WORDS_PER_PAGE);
          text.set(joinUnits(newPageWords));
        }, 300); // Fade duration
      }, 1500); // Linger duration
    }

    isVisible.set(true);
    if (!isPaginating) isFading.set(false);

    // After the final segment: keep visible, then fade out. A result longer
    // than the shown page stays up (the bubble offers "Show all").
    hasMore.set(isFinal && allWords.length > pageEnd);
    finalShown = isFinal;
    if (isFinal) {
      // Cancel any pagination in progress
      if (pageLinger) clearTimeout(pageLinger);
      isPaginating = false;
      armFade();
    }
  }

  function hide(): void {
    isVisible.set(false);
    text.set('');
    fullText.set('');
    hasMore.set(false);
    isFading.set(false);
    pageIndex.set(0); // Reset for next recording
    finalShown = false;
  }

  function armFade(): void {
    if (fadeTimeout) clearTimeout(fadeTimeout);
    fadeTimeout = null;
    if (fadeHeld || get(hasMore)) return;
    fadeTimeout = setTimeout(() => {
      isFading.set(true);
      // After fade animation (500ms), hide completely
      fadeTimeout = setTimeout(hide, 500);
    }, FINAL_LINGER_MS);
  }

  function holdFade(): void {
    fadeHeld = true;
    if (fadeTimeout && !get(isFading)) {
      clearTimeout(fadeTimeout);
      fadeTimeout = null;
    }
  }

  function releaseFade(): void {
    fadeHeld = false;
    if (finalShown && get(isVisible) && !get(isFading)) armFade();
  }

  function fadeOutNow(): void {
    if (!get(isVisible) || get(isFading)) return;
    clearTimeouts();
    isPaginating = false;
    isFading.set(true);
    // Same 500ms fade-then-hide as the end of the linger timer above.
    fadeTimeout = setTimeout(() => {
      fadeTimeout = null;
      hide();
    }, 500);
  }

  function reset(): void {
    clearTimeouts();
    text.set('');
    isVisible.set(false);
    isFading.set(false);
    pageIndex.set(0);
    isShowingOriginal.set(false);
    isTransforming.set(false);
    isSilenceResult.set(false);
    fullText.set('');
    hasMore.set(false);
    finalShown = false;
    fadeHeld = false;
    isPaginating = false;
  }

  function cleanup(): void {
    clearTimeouts();
  }

  return {
    text: { subscribe: text.subscribe },
    isVisible: { subscribe: isVisible.subscribe },
    isFading: { subscribe: isFading.subscribe },
    pageIndex: { subscribe: pageIndex.subscribe },
    isShowingOriginal: { subscribe: isShowingOriginal.subscribe },
    isTransforming: { subscribe: isTransforming.subscribe },
    isSilenceResult: { subscribe: isSilenceResult.subscribe },
    fullText: { subscribe: fullText.subscribe },
    hasMore: { subscribe: hasMore.subscribe },
    handleSegment,
    holdFade,
    releaseFade,
    reset,
    fadeOutNow,
    cleanup,
  };
}
