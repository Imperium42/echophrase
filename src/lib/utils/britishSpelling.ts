// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * US -> UK spelling for transcripts ("color" -> "colour").
 *
 * No model can be told which English to write, so this runs on the finished text. The
 * words come from VarCon (`scripts/gen-british-spelling.mjs`), which leaves out words
 * whose UK spelling depends on the meaning (check/cheque, program/programme).
 */
import spellings from '#lib/data/british-spelling.json';
import { bareLanguageCode } from '#lib/utils/languageNames.ts';

const BRITISH = new Map<string, string>(Object.entries(spellings));

/**
 * A whole word that is not part of an identifier, path, address or domain
 * ("color_id", "/color", "@color", "theater.com").
 */
const WORD_PATTERN =
  /(?<![\p{L}\p{N}_@#/\\]|[\p{L}\p{N}]\.)[A-Za-z]+(?![\p{L}\p{N}_@/\\]|\.[\p{L}\p{N}])/gu;

/** Nothing but opening quotes/brackets between the last sentence end and here. */
const SENTENCE_START = /(?:^|[.!?:\n])[\s"'“‘([]*$/;

const CAPITALIZED = /^[A-Z][a-z]+$/;
const LOWERCASE = /^[a-z]+$/;

/**
 * Write US spellings the UK way. A capitalized word inside a sentence is most likely a
 * name ("World Trade Center") and stays, as does a word in capitals.
 */
export function toBritishSpelling(text: string): string {
  return text.replace(WORD_PATTERN, (word: string, offset: number) => {
    const british = BRITISH.get(word.toLowerCase());
    if (!british) return word;
    if (LOWERCASE.test(word)) return british;
    if (!CAPITALIZED.test(word) || !SENTENCE_START.test(text.slice(0, offset))) return word;
    return british.charAt(0).toUpperCase() + british.slice(1);
  });
}

function usesLatinScript(code: string): boolean {
  try {
    return new Intl.Locale(bareLanguageCode(code)).maximize().script === 'Latn';
  } catch {
    // A code Intl does not accept (a hand-edited settings file): assume the risky case.
    return true;
  }
}

/**
 * The chosen languages, other than English, that use the Latin alphabet. They can share a
 * word with the list ("color" is Spanish too), which then changes as well.
 */
export function languagesSharingSpellings(spokenLanguages: string[]): string[] {
  return spokenLanguages.filter(code => bareLanguageCode(code) !== 'en' && usesLatinScript(code));
}

/**
 * Apply the "English Spelling" setting to a transcript, whatever the spoken languages:
 * English words turn up in dictation in other languages too.
 */
export function applyEnglishSpellingSetting(
  text: string,
  settings: { english_spelling?: string } | null
): string {
  return settings?.english_spelling === 'uk' ? toBritishSpelling(text) : text;
}
