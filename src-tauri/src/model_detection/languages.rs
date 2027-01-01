// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Which languages each voice model transcribes, as lowercase codes (ISO 639-1,
//! or 639-3 where there is no two-letter code: `yue`, `fil`).
//!
//! The frontend holds the same lists (`languageCodes` in `src/lib/types/models.ts`)
//! for the Settings warning and the model picker; a frontend test reads this
//! file and fails when the two differ.

use super::model_selector::model_ids;

pub const PARAKEET_TDT: &[&str] = &[
    "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt",
    "pl", "pt", "ro", "ru", "sk", "sl", "es", "sv", "uk",
];

pub const PARAKEET_EOU: &[&str] = &["en"];

/// The 30 languages Qwen3-ASR is trained to name. Its Chinese dialects count as `zh`.
pub const QWEN3_ASR: &[&str] = &[
    "zh", "yue", "en", "ar", "de", "fr", "es", "pt", "id", "it", "ko", "ru", "th", "vi", "ja",
    "tr", "hi", "ms", "nl", "sv", "da", "fi", "pl", "cs", "fil", "fa", "el", "hu", "mk", "ro",
];

/// The keys of `language_slots` in the model's `config.json`.
pub const COHERE_NANO: &[&str] = &[
    "ar", "zh", "nl", "en", "fr", "de", "el", "it", "ja", "ko", "pl", "pt", "es", "vi",
];

/// The model's languages, or `None` for a model whose languages are not known.
pub fn of_model(model_id: &str) -> Option<&'static [&'static str]> {
    match model_id {
        model_ids::PARAKEET_TDT => Some(PARAKEET_TDT),
        model_ids::PARAKEET_EOU => Some(PARAKEET_EOU),
        model_ids::QWEN3_ASR => Some(QWEN3_ASR),
        model_ids::COHERE_NANO => Some(COHERE_NANO),
        _ => None,
    }
}

/// "ja-JP" and "ja_JP.UTF-8" -> "ja".
fn bare(code: &str) -> String {
    code.trim()
        .to_ascii_lowercase()
        .split(['-', '_', '.'])
        .next()
        .unwrap_or("")
        .to_string()
}

/// Whether the model transcribes every one of `languages`.
pub fn covers(model_id: &str, languages: &[String]) -> bool {
    of_model(model_id).is_some_and(|known| {
        languages
            .iter()
            .all(|language| known.contains(&bare(language).as_str()))
    })
}

/// The language a system locale stands for, in every OS's tag shape
/// (POSIX `ja_JP.UTF-8`, BCP-47 `zh-Hant-TW`).
///
/// English for the POSIX neutral locales (`C`, `C.UTF-8`, `POSIX`): they mean
/// no locale was ever configured (bare WSL, minimal containers), not that the
/// user speaks something else. Cantonese for Chinese in Hong Kong and Macau.
pub fn locale_language(locale: &str) -> String {
    let locale = locale.trim().to_ascii_lowercase();
    // Matched exactly (plus the "c.<charset>" form) so real language codes
    // beginning with 'c' - ca (Catalan), cs (Czech), cy (Welsh) - still count.
    if locale.is_empty() || matches!(locale.as_str(), "c" | "posix") || locale.starts_with("c.") {
        return "en".to_string();
    }
    let language = bare(&locale);
    let cantonese_region = ["hk", "mo"].iter().any(|region| {
        locale.contains(&format!("-{region}")) || locale.contains(&format!("_{region}"))
    });
    if language == "zh" && cantonese_region {
        return "yue".to_string();
    }
    language
}

/// The Spoken Languages of a new install, from the system's locales (see
/// [`system_locales`]): each language some model here transcribes, once, in
/// order. Empty leaves the choice to the model: no locale configured, or only
/// languages no model knows.
pub fn first_run_spoken_languages(system_locales: &[String]) -> Vec<String> {
    let mut languages: Vec<String> = Vec::new();
    for locale in system_locales {
        let locale = locale.trim();
        let language = locale_language(locale);
        // `locale_language` reads the neutral locales as English; they say
        // nothing about what the user speaks.
        let neutral = language == "en" && bare(locale) != "en";
        let known = [PARAKEET_TDT, PARAKEET_EOU, QWEN3_ASR, COHERE_NANO]
            .iter()
            .any(|list| list.contains(&language.as_str()));
        if !neutral && known && !languages.contains(&language) {
            languages.push(language);
        }
    }
    languages
}

/// What the OS says about the user's languages, most telling first: the system
/// locale, the languages of the installed keyboards and input methods (Windows;
/// someone with a Chinese input method next to an English keyboard dictates in
/// both), then the preferred-language list. None of it needs a permission.
pub fn system_locales() -> Vec<String> {
    let mut locales: Vec<String> = sys_locale::get_locale().into_iter().collect();
    #[cfg(windows)]
    locales.extend(keyboard_locales());
    locales.extend(sys_locale::get_locales());
    locales
}

/// The locale of every installed keyboard layout and input method, eg
/// `["en-US", "zh-TW"]`.
#[cfg(windows)]
fn keyboard_locales() -> Vec<String> {
    use windows_sys::Win32::Globalization::LCIDToLocaleName;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutList;

    /// `LOCALE_NAME_MAX_LENGTH`, in UTF-16 units with the terminator.
    const NAME_LEN: usize = 85;

    // SAFETY: a null buffer with size 0 only asks for the count.
    let count = unsafe { GetKeyboardLayoutList(0, std::ptr::null_mut()) };
    let Ok(len) = usize::try_from(count) else {
        return Vec::new();
    };
    let mut layouts = vec![std::ptr::null_mut(); len];
    // SAFETY: `layouts` holds `count` handles, the size passed.
    let filled = unsafe { GetKeyboardLayoutList(count, layouts.as_mut_ptr()) };
    layouts.truncate(usize::try_from(filled).unwrap_or(0));

    layouts
        .into_iter()
        .filter_map(|layout| {
            // The low word of a layout handle is its language identifier.
            let language_id = (layout as usize & 0xFFFF) as u32;
            let mut name = [0u16; NAME_LEN];
            // SAFETY: `name` is a writable buffer of the length passed.
            let written =
                unsafe { LCIDToLocaleName(language_id, name.as_mut_ptr(), NAME_LEN as i32, 0) };
            let chars = usize::try_from(written).ok()?.checked_sub(1)?;
            (chars > 0).then(|| String::from_utf16_lossy(&name[..chars]))
        })
        .collect()
}

/// The languages the model is picked for: the user's Spoken Languages, or with
/// none chosen, the language of the system.
pub fn dictation_languages(spoken: &[String], system_locale: Option<&str>) -> Vec<String> {
    if !spoken.is_empty() {
        return spoken.to_vec();
    }
    vec![locale_language(system_locale.unwrap_or(""))]
}

/// [`dictation_languages`] of this install.
pub fn current_dictation_languages() -> Vec<String> {
    let spoken = crate::settings::AppSettings::load()
        .map(|settings| settings.spoken_languages)
        .unwrap_or_default();
    dictation_languages(&spoken, sys_locale::get_locale().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(list: &[&str]) -> Vec<String> {
        list.iter().map(|code| code.to_string()).collect()
    }

    #[test]
    fn a_locale_stands_for_its_language_in_every_tag_shape() {
        for tag in [
            "en-US",
            "en_GB.UTF-8",
            "en",
            "EN_US.UTF-8",
            "C",
            "C.UTF-8",
            "POSIX",
            "",
        ] {
            assert_eq!(locale_language(tag), "en", "{tag:?}");
        }
        for (tag, language) in [
            ("ja-JP", "ja"),
            ("ja_JP.UTF-8", "ja"),
            ("ko", "ko"),
            ("zh-Hant-TW", "zh"),
            ("zh_CN.UTF-8", "zh"),
            ("zh-SG", "zh"),
            ("de-DE", "de"),
            // Starts with 'c' but is a real language, not the neutral locale.
            ("ca-ES", "ca"),
            ("cs_CZ.UTF-8", "cs"),
            // Hong Kong and Macau mostly speak Cantonese.
            ("zh-HK", "yue"),
            ("zh-Hant-HK", "yue"),
            ("zh_HK.UTF-8", "yue"),
            ("zh-Hant-MO", "yue"),
            ("yue-HK", "yue"),
            // Codes that merely start like another one.
            ("arn-CL", "arn"),
            ("kok-IN", "kok"),
        ] {
            assert_eq!(locale_language(tag), language, "{tag}");
        }
    }

    #[test]
    fn spoken_languages_come_before_the_system_language() {
        assert_eq!(
            dictation_languages(&codes(&["ja", "en"]), Some("de-DE")),
            ["ja", "en"]
        );
        assert_eq!(dictation_languages(&[], Some("de-DE")), ["de"]);
        assert_eq!(dictation_languages(&[], None), ["en"]);
    }

    #[test]
    fn coverage_needs_every_language() {
        assert!(covers(model_ids::PARAKEET_TDT, &codes(&["en", "de"])));
        assert!(!covers(model_ids::PARAKEET_TDT, &codes(&["en", "ja"])));
        assert!(covers(model_ids::COHERE_NANO, &codes(&["zh-TW", "en"])));
        assert!(!covers(model_ids::COHERE_NANO, &codes(&["yue"])));
        assert!(covers(model_ids::QWEN3_ASR, &codes(&["yue", "th"])));
        assert!(covers(model_ids::PARAKEET_EOU, &[]));
        assert!(!covers("unknown-model", &codes(&["en"])));
    }

    #[test]
    fn the_lists_have_the_published_sizes_and_no_repeats() {
        for (list, size) in [
            (PARAKEET_TDT, 25),
            (PARAKEET_EOU, 1),
            (QWEN3_ASR, 30),
            (COHERE_NANO, 14),
        ] {
            let unique: std::collections::HashSet<_> = list.iter().collect();
            assert_eq!(unique.len(), size);
            assert_eq!(list.len(), size);
        }
    }

    fn first_run(locales: &[&str]) -> Vec<String> {
        let locales: Vec<String> = locales.iter().map(|locale| locale.to_string()).collect();
        first_run_spoken_languages(&locales)
    }

    #[test]
    fn first_run_takes_the_system_and_keyboard_languages() {
        assert_eq!(first_run(&["en-US"]), vec!["en"]);
        assert_eq!(first_run(&["ja_JP.UTF-8"]), vec!["ja"]);
        assert_eq!(first_run(&["zh-HK"]), vec!["yue"]);
        // System locale, two keyboards, the preferred list: each language once.
        assert_eq!(
            first_run(&["en-US", "en-US", "zh-TW", "en-US", "zh-Hant-TW"]),
            vec!["en", "zh"]
        );
    }

    #[test]
    fn first_run_stays_empty_without_a_usable_system_language() {
        assert!(first_run(&[]).is_empty());
        assert!(first_run(&["", "C.UTF-8", "POSIX"]).is_empty());
        // Hebrew: no model here transcribes it. The English keyboard next to it counts.
        assert!(first_run(&["he-IL"]).is_empty());
        assert_eq!(first_run(&["he-IL", "en-US"]), vec!["en"]);
    }

    /// Calls the real OS APIs: must not panic, whatever the machine reports.
    #[test]
    fn system_locales_reads_this_machine() {
        let locales = system_locales();
        println!("system locales: {locales:?}");
        println!(
            "first run would choose: {:?}",
            first_run_spoken_languages(&locales)
        );
        assert!(locales.iter().all(|locale| locale.len() < 86));
    }
}
