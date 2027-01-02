// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { modelCleansTranscripts } from '#lib/types/models.ts';
import { applyEnglishSpellingSetting } from '#lib/utils/britishSpelling.ts';
import { bareLanguageCode } from '#lib/utils/languageNames.ts';
import type { TranscriptionResult } from '#lib/types/transcription.ts';

/**
 * Default JSON metadata template with placeholder variables
 */
export const DEFAULT_JSON_TEMPLATE = `{
  "id": "{{id}}",
  "text": "{{text}}",
  "timestamp": "{{timestamp}}",
  "language": "{{language}}",
  "model": "{{model}}",
  "duration": {{duration}}
}`;

/**
 * Common filler words/sounds to remove from transcriptions
 * Case-insensitive patterns that match whole words or standalone occurrences
 */
const FILLER_PATTERNS = [
  // English filler sounds
  /\b(uh|uhh|uhhh|um|umm|ummm|er|err|errr|ah|ahh|ahhh)\b/gi,
  // Repeated "like" as filler (but not "I like X")
  /\b(like,?\s+like)\b/gi,
  // "You know" as filler
  /\b(you know,?\s*)/gi,
  // "I mean" at start of sentences
  /^(I mean,?\s*)/gim,
  // Stutters/false starts (word-word pattern)
  /\b(\w+)-\1\b/gi,
];

/**
 * Remove filler words and sounds from text
 * Cleans up "um", "uh", "you know", etc. and normalizes whitespace.
 * Private on purpose: go through applyFillerWordSetting, which skips models
 * that already did this themselves.
 */
function removeFillerWords(text: string): string {
  let cleaned = text;

  for (const pattern of FILLER_PATTERNS) {
    cleaned = cleaned.replace(pattern, ' ');
  }

  // Clean up resulting double spaces and trim
  cleaned = cleaned
    .replace(/\s{2,}/g, ' ') // Multiple spaces to single
    .replace(/\s+([.,!?])/g, '$1') // Remove space before punctuation
    .replace(/,\s*,/g, ',') // Remove double commas
    // A filler that opened a sentence leaves its comma behind ("Um, we" -> ", we")
    .replace(/^\s*,\s*(\S)/, (_, next: string) => next.toUpperCase())
    .replace(
      /([.!?])\s*,\s*(\S)/g,
      (_, end: string, next: string) => `${end} ${next.toUpperCase()}`
    )
    .trim();

  return cleaned;
}

/**
 * Apply the "Remove Filler Words" setting to a transcript.
 *
 * The patterns above are English and delete real words in other languages (German
 * "er" and "um", Portuguese "um", Dutch "er"). So the rule is skipped:
 * - for a model that leaves fillers out itself (the Rust side passes it the setting);
 * - when the user chose Spoken Languages and English is not one of them. With none
 *   chosen the language is not known, and the rule runs as it always did.
 */
export function applyFillerWordSetting(
  text: string,
  settings: {
    remove_filler_words?: boolean;
    model?: string;
    spoken_languages?: string[];
  } | null
): string {
  if (settings?.remove_filler_words === false) return text;
  if (modelCleansTranscripts(settings?.model)) return text;
  const spoken = settings?.spoken_languages ?? [];
  if (spoken.length > 0 && !spoken.some(code => bareLanguageCode(code) === 'en')) return text;
  return removeFillerWords(text);
}

/**
 * The app's own name, which speech models often split ("Echo phrase") or
 * lowercase. Matches "echo phrase", "echo-phrase" and "echophrase" in any case;
 * the trailing `\b` leaves "echo phrases" and "echo phrasebook" alone.
 */
const BRAND_NAME_PATTERN = /\becho[\s-]*phrase\b/gi;

/** Always-on fix: spell the app's name "Echophrase". */
export function fixBrandName(text: string): string {
  return text.replace(BRAND_NAME_PATTERN, 'Echophrase');
}

/**
 * Spoken punctuation phrase -> symbol. Leading whitespace/punctuation the model
 * put before the phrase and trailing punctuation after it are eaten, so
 * "working? Question mark." becomes "working?". `\b` on both ends keeps
 * "question marks" and "questionable" untouched. The optional tail captures the
 * whitespace + first letter of the next word so it can be capitalized.
 */
const SPOKEN_PUNCTUATION_PATTERN =
  /[\s,.;:!?]*\b(question[\s-]+mark|exclamation[\s-]+(?:mark|point))\b[,.;:!?]*(?:(\s+)(\p{L})?)?/giu;

/**
 * Convert spoken "question mark" / "exclamation mark" (or "point") into a
 * literal "?" / "!", capitalizing the word that follows.
 */
export function convertSpokenPunctuation(text: string): string {
  return text.replace(
    SPOKEN_PUNCTUATION_PATTERN,
    (_match, phrase: string, space?: string, nextLetter?: string) => {
      const symbol = phrase.toLowerCase().startsWith('question') ? '?' : '!';
      return symbol + (space ?? '') + (nextLetter?.toUpperCase() ?? '');
    }
  );
}

/**
 * Append a trailing space when the text does not end with sentence-ending
 * punctuation (. ! ?). Lets the user pause mid-sentence and keep dictating
 * without the next chunk gluing onto the previous one.
 *
 * Only affects plain-text output; JSON/templated formats are handled by the
 * caller before formatting. Returns the text unchanged when it already ends in
 * terminal punctuation or is empty/whitespace-only.
 */
/**
 * Append a single trailing space so the next dictation doesn't glue onto this
 * one. Incomplete text (no . ! ?) and complete sentences are controlled by
 * separate settings. Returns the text unchanged when it's empty/whitespace-only
 * or the matching setting is off.
 */
export function appendTrailingSpace(
  text: string,
  opts: { incomplete: boolean; complete: boolean }
): string {
  const trimmedEnd = text.replace(/\s+$/, '');
  if (trimmedEnd.length === 0) return text;
  const isComplete = /[.!?]$/.test(trimmedEnd);
  const wanted = isComplete ? opts.complete : opts.incomplete;
  return wanted ? trimmedEnd + ' ' : text;
}

export function appendTrailingSpaceIfIncomplete(text: string): string {
  const trimmedEnd = text.replace(/\s+$/, '');
  if (trimmedEnd.length > 0 && !/[.!?]$/.test(trimmedEnd)) {
    return trimmedEnd + ' ';
  }
  return text;
}

/**
 * Number word to digit mapping
 * Covers 0-20, decades, and large numbers
 */
const NUMBER_WORDS: Record<string, string> = {
  zero: '0',
  one: '1',
  two: '2',
  three: '3',
  four: '4',
  five: '5',
  six: '6',
  seven: '7',
  eight: '8',
  nine: '9',
  ten: '10',
  eleven: '11',
  twelve: '12',
  thirteen: '13',
  fourteen: '14',
  fifteen: '15',
  sixteen: '16',
  seventeen: '17',
  eighteen: '18',
  nineteen: '19',
  twenty: '20',
  thirty: '30',
  forty: '40',
  fifty: '50',
  sixty: '60',
  seventy: '70',
  eighty: '80',
  ninety: '90',
  hundred: '100',
  thousand: '1000',
  million: '1000000',
  billion: '1000000000',
};

/**
 * Convert number words to digits
 * "one, two, three" → "1, 2, 3"
 * Preserves case-insensitivity and punctuation
 */
export function convertNumberWordsToDigits(text: string): string {
  let result = text;

  // Sort by length descending to match longer words first (e.g., "seventeen" before "seven")
  const sortedWords = Object.keys(NUMBER_WORDS).sort((a, b) => b.length - a.length);

  for (const word of sortedWords) {
    // Match word boundaries, case-insensitive
    const pattern = new RegExp(`\\b${word}\\b`, 'gi');
    result = result.replace(pattern, NUMBER_WORDS[word]);
  }

  return result;
}

/**
 * Utility composable for transcript formatting
 * Handles different output formats including text and JSON
 */
/**
 * A text rule with its own setting that can change a transcript after the
 * model is done. Plain rules only: a model's own clean mode is not one.
 */
export type TextRuleId = 'fillerWords' | 'spokenPunctuation' | 'britishSpelling' | 'numericDigits';

/** The setting behind each rule: its name's locale key (also what Settings search finds it by). */
export const TEXT_RULE_SETTING_KEYS: Record<TextRuleId, string> = {
  fillerWords: 'recordingSettings.removeFillerWords',
  spokenPunctuation: 'recordingSettings.convertSpokenPunctuation',
  britishSpelling: 'languageSettings.englishSpelling',
  numericDigits: 'recordingSettings.normalizeNumbers',
};

export interface TextRuleSettings {
  remove_filler_words?: boolean;
  model?: string;
  spoken_languages?: string[];
  convert_spoken_punctuation?: boolean;
  english_spelling?: string;
  use_numeric_digits?: boolean;
  append_space_incomplete?: boolean;
  append_space_complete?: boolean;
}

/** A rule that changed the text, with the text just before and just after it. */
export interface AppliedTextRule {
  id: TextRuleId;
  before: string;
  after: string;
}

export interface TextRulesResult {
  text: string;
  /** The rules that changed this text, in the order they ran. */
  applied: AppliedTextRule[];
  /**
   * Id of the model that was asked to leave filler words out itself, else
   * null. The app never sees what it left out, or whether it left out anything.
   */
  cleanedByModel: string | null;
}

/**
 * Run every text rule the settings ask for, in the one order all outputs use.
 *
 * `trailingSpace` is off for files: they are one-off results, not part of a
 * flowing dictation.
 */
export function applyTextRules(
  text: string,
  settings: TextRuleSettings | null,
  { trailingSpace }: { trailingSpace: boolean }
): TextRulesResult {
  const applied: AppliedTextRule[] = [];

  // The filler rule also tidies spaces, so "did the text change" would over-report.
  const hasFiller = FILLER_PATTERNS.some(pattern => text.search(pattern) >= 0);
  let cleaned = applyFillerWordSetting(text, settings);
  if (hasFiller && cleaned !== text) {
    applied.push({ id: 'fillerWords', before: text, after: cleaned });
  }

  // Always spell the app's name right ("Echo phrase" -> "Echophrase")
  cleaned = fixBrandName(cleaned);

  // Spoken "question mark" / "exclamation mark" -> ? / ! (default: true).
  // Runs before the trailing-space step so a converted "?" ends the sentence.
  if (settings?.convert_spoken_punctuation !== false) {
    const converted = convertSpokenPunctuation(cleaned);
    if (converted !== cleaned) {
      applied.push({ id: 'spokenPunctuation', before: cleaned, after: converted });
    }
    cleaned = converted;
  }

  // After spoken punctuation, so a word after a converted "?" counts as a sentence start.
  const respelled = applyEnglishSpellingSetting(cleaned, settings);
  if (respelled !== cleaned) {
    applied.push({ id: 'britishSpelling', before: cleaned, after: respelled });
  }
  cleaned = respelled;

  if (settings?.use_numeric_digits === true) {
    const converted = convertNumberWordsToDigits(cleaned);
    if (converted !== cleaned) {
      applied.push({ id: 'numericDigits', before: cleaned, after: converted });
    }
    cleaned = converted;
  }

  // Trailing space so the next dictation flows naturally (separate settings
  // for mid-sentence pauses and complete sentences).
  if (trailingSpace) {
    cleaned = appendTrailingSpace(cleaned, {
      incomplete: settings?.append_space_incomplete !== false,
      complete: settings?.append_space_complete !== false,
    });
  }

  const cleanedByModel =
    settings?.remove_filler_words !== false && modelCleansTranscripts(settings?.model)
      ? (settings?.model ?? null)
      : null;

  return { text: cleaned, applied, cleanedByModel };
}

export function useTranscriptFormatter() {
  /**
   * Apply template variables to JSON template
   * Replaces {{variable}} placeholders with actual values
   */
  function applyTemplateVariables(template: string, result: TranscriptionResult): string {
    return template
      .replace(/\{\{id\}\}/g, result.id)
      .replace(/\{\{text\}\}/g, result.text.replace(/"/g, '\\"')) // Escape quotes in text
      .replace(/\{\{timestamp\}\}/g, result.timestamp.toISOString())
      .replace(/\{\{language\}\}/g, result.language || 'en')
      .replace(/\{\{model\}\}/g, result.model || 'unknown')
      .replace(/\{\{duration\}\}/g, String(result.duration || 0));
  }

  /**
   * Format transcription result based on output format
   * @param result The transcription result to format
   * @param format The output format (text, json)
   * @param options Optional formatting options including custom template
   */
  function formatOutput(
    result: TranscriptionResult,
    format: string,
    options?: { customTemplate?: string }
  ): string {
    switch (format) {
      case 'json':
        // Use custom template if provided, otherwise use default JSON
        if (options?.customTemplate) {
          return applyTemplateVariables(options.customTemplate, result);
        }
        return JSON.stringify(result, null, 2);
      default:
        return result.text;
    }
  }

  /**
   * Format time duration as human-readable string
   */
  function formatDuration(seconds: number): string {
    if (seconds < 60) {
      return `${Math.round(seconds)}s`;
    } else if (seconds < 3600) {
      const mins = Math.floor(seconds / 60);
      const secs = Math.round(seconds % 60);
      return `${mins}m ${secs}s`;
    } else {
      const hours = Math.floor(seconds / 3600);
      const mins = Math.floor((seconds % 3600) / 60);
      return `${hours}h ${mins}m`;
    }
  }

  return {
    formatOutput,
    formatDuration,
  };
}
