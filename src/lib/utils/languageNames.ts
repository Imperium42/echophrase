// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Language names for spoken-language codes ("ja", "zh", "yue").
 *
 * The names come from the webview's own data (`Intl.DisplayNames`), so there is no
 * table of names to maintain or translate here.
 */

/** "ja-JP" and "ja_jp" -> "ja". What a model's `languageCodes` are compared with. */
export function bareLanguageCode(code: string): string {
  return code.trim().toLowerCase().split(/[-_]/)[0];
}

function displayName(code: string, inLocale: string): string {
  try {
    const name = new Intl.DisplayNames([inLocale], { type: 'language', fallback: 'none' }).of(code);
    if (!name) return code;
    // Many languages write their own name in lowercase ("français"); a list entry is not
    // mid-sentence.
    return name.charAt(0).toLocaleUpperCase(inLocale) + name.slice(1);
  } catch {
    // A code Intl does not accept (a hand-edited settings file).
    return code;
  }
}

/** The language's name in the UI language: "Japanese". */
export function languageName(code: string, uiLocale: string): string {
  return displayName(code, uiLocale);
}

/** The language's name in that language: "日本語". */
export function nativeLanguageName(code: string): string {
  return displayName(code, code);
}

/** Name plus native name, "Japanese (日本語)", or one name when they are the same. */
export function languageLabel(code: string, uiLocale: string): string {
  const name = languageName(code, uiLocale);
  const native = nativeLanguageName(code);
  return name.toLowerCase() === native.toLowerCase() ? name : `${name} (${native})`;
}

/** The codes in the order of their names in the UI language. */
export function sortByLanguageName(codes: string[], uiLocale: string): string[] {
  const collator = new Intl.Collator(uiLocale);
  return [...codes].sort((a, b) =>
    collator.compare(languageName(a, uiLocale), languageName(b, uiLocale))
  );
}

/** "English and Japanese", joined the way the UI language does it. */
export function languageList(codes: string[], uiLocale: string): string {
  const names = codes.map(code => languageName(code, uiLocale));
  return new Intl.ListFormat(uiLocale, { style: 'long', type: 'conjunction' }).format(names);
}
