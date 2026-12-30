// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Transform module for post-processing transcription output
//!
//! Uses local ONNX LLMs to fix grammar, spelling, and punctuation.

pub mod opencc;
mod t5_grammar;

pub use t5_grammar::T5GrammarCorrector;

/// Apply the user's `chinese_script` setting to transcription output.
/// No-op for text without Han characters.
///
/// `spoken_language` is the language setting. With Japanese picked nothing is
/// converted: a short text like 会議 has no kana to recognize it by.
pub fn convert_chinese_script(text: String, setting: &str, spoken_language: &str) -> String {
    if spoken_language.split(['-', '_']).next() == Some("ja") {
        return text;
    }
    opencc::convert(text, opencc::ChineseScript::from_setting(setting))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_as_the_spoken_language_turns_the_conversion_off() {
        let convert = |text: &str, language: &str| {
            convert_chinese_script(text.to_string(), "traditional", language)
        };
        assert_eq!(convert("会議", "ja"), "会議");
        assert_eq!(convert("会議", "ja-JP"), "会議");
        assert_eq!(convert("会议", "zh"), "會議");
        assert_eq!(convert("会议", "auto"), "會議");
    }
}
