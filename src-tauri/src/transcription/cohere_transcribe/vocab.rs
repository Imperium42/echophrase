// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! `vocab.txt`: the decoder prompt and token ids to text.

use anyhow::{Context, Result, anyhow};
use std::collections::HashMap;
use std::path::Path;

use super::config::CohereTranscribeConfig;

/// Tokens in the decoder prompt.
pub const PROMPT_LEN: usize = 6;

/// SentencePiece's word-boundary marker.
const SPACE_MARKER: &str = "\u{2581}";

pub struct Vocab {
    tokens: Vec<String>,
    ids: HashMap<String, i64>,
    /// `<|endoftext|>`: decoding stops here.
    pub end_of_text: i64,
}

impl Vocab {
    pub fn load(model_dir: &Path) -> Result<Self> {
        let path = model_dir.join("vocab.txt");
        let data =
            std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        Self::parse(&data).with_context(|| format!("parse {}", path.display()))
    }

    /// One `<token> <id>` per line. The token may itself contain a space, so the
    /// LAST space separates the two.
    fn parse(text: &str) -> Result<Self> {
        let mut ids = HashMap::new();
        for line in text.lines().filter(|line| !line.is_empty()) {
            let (token, id) = line
                .rsplit_once(' ')
                .ok_or_else(|| anyhow!("line without an id: {line:?}"))?;
            let id: u32 = id.parse().with_context(|| format!("bad id in {line:?}"))?;
            ids.insert(token.to_string(), i64::from(id));
        }

        let mut tokens = vec![String::new(); ids.len()];
        for (token, &id) in &ids {
            *tokens
                .get_mut(id as usize)
                .ok_or_else(|| anyhow!("id {id} is outside the vocabulary"))? = token.clone();
        }
        let end_of_text = *ids
            .get("<|endoftext|>")
            .ok_or_else(|| anyhow!("no <|endoftext|> token"))?;
        Ok(Self {
            tokens,
            ids,
            end_of_text,
        })
    }

    fn id(&self, token: &str) -> Result<i64> {
        self.ids
            .get(token)
            .copied()
            .ok_or_else(|| anyhow!("token {token:?} is not in vocab.txt"))
    }

    /// The decoder prompt. `language` is a key of `config.language_slots`;
    /// `None`, or a language the model does not know, lets the model detect it.
    pub fn prompt(
        &self,
        config: &CohereTranscribeConfig,
        language: Option<&str>,
        clean: bool,
    ) -> Result<[i64; PROMPT_LEN]> {
        let language = match language.and_then(|code| config.language_slots.get(code)) {
            Some(&id) => id,
            None => self.id("<|unklang|>")?,
        };
        Ok([
            self.id(SPACE_MARKER)?,
            self.id("<|startofcontext|>")?,
            self.id("<|startoftranscript|>")?,
            self.id("<|pnc|>")?,
            self.id(if clean { "<|clean|>" } else { "<|verbatim|>" })?,
            language,
        ])
    }

    /// Text of generated token ids, without the special tokens.
    pub fn decode(&self, ids: &[i64]) -> String {
        let mut bytes: Vec<u8> = Vec::new();
        for token in ids.iter().filter_map(|&id| self.tokens.get(id as usize)) {
            if token.starts_with("<|") || token == "<unk>" || token == "<pad>" {
                continue;
            }
            match raw_byte(token) {
                Some(byte) => bytes.push(byte),
                None => bytes.extend(token.replace(SPACE_MARKER, " ").bytes()),
            }
        }
        String::from_utf8_lossy(&bytes).trim().to_string()
    }
}

/// The byte of a `<0xNN>` token.
fn raw_byte(token: &str) -> Option<u8> {
    let hex = token.strip_prefix("<0x")?.strip_suffix('>')?;
    if hex.len() != 2 {
        return None;
    }
    u8::from_str_radix(hex, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VOCAB: &str = "<unk> 0\n<|nospeech|> 1\n<pad> 2\n<|endoftext|> 3\n\
        <|startoftranscript|> 4\n<|pnc|> 5\n<|startofcontext|> 6\n<|verbatim|> 7\n<|clean|> 8\n\
        <|unklang|> 9\n<|en|> 10\n<|zh|> 11\n\u{2581} 12\n\u{2581}Test 13\nas 14\n<0xE4> 15\n\
        <0xBD> 16\n<0xA0> 17\na b 18\n";

    fn vocab() -> Vocab {
        Vocab::parse(VOCAB).unwrap()
    }

    fn config() -> CohereTranscribeConfig {
        serde_json::from_str(
            r#"{"model_type": "cohere-transcribe-2", "language_slots": {"en": 10, "zh": 11},
                "features_size": 128, "subsampling_factor": 8, "max_sequence_length": 512,
                "decoder_layers": 4, "decoder_kv_size": 512}"#,
        )
        .unwrap()
    }

    #[test]
    fn builds_the_prompt_for_mode_and_language() {
        let prompt = |language, clean| vocab().prompt(&config(), language, clean).unwrap();
        assert_eq!(prompt(None, false), [12, 6, 4, 5, 7, 9]);
        assert_eq!(prompt(Some("en"), true), [12, 6, 4, 5, 8, 10]);
        assert_eq!(prompt(Some("zh"), false), [12, 6, 4, 5, 7, 11]);
        // Not one of the model's languages: automatic detection.
        assert_eq!(prompt(Some("ru"), true), [12, 6, 4, 5, 8, 9]);
    }

    #[test]
    fn splits_a_line_on_its_last_space() {
        assert_eq!(vocab().id("a b").unwrap(), 18);
        let spaces = Vocab::parse("<|endoftext|> 0\n  1\n").unwrap();
        assert_eq!(spaces.id(" ").unwrap(), 1);
    }

    #[test]
    fn decodes_markers_bytes_and_skips_special_tokens() {
        // "▁Test" "as" "▁" + the three bytes of "你", between special tokens.
        let ids = [10, 13, 14, 12, 15, 16, 17, 0, 2, 3];
        assert_eq!(vocab().decode(&ids), "Testas 你");
        assert_eq!(vocab().decode(&[1]), "");
        // A cut-off multi-byte character must not lose the rest.
        assert_eq!(vocab().decode(&[13, 15]), "Test\u{FFFD}");
    }

    #[test]
    fn rejects_malformed_vocabularies() {
        assert!(Vocab::parse("<|endoftext|> 0\nnoid\n").is_err());
        assert!(Vocab::parse("<|endoftext|> 7\n").is_err());
        assert!(Vocab::parse("a 0\n").is_err());
    }
}
