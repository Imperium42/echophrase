// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Token vocabulary: id to piece, the token classes the window merge needs,
//! and tokens to text.
//!
//! The classes (word start, punctuation only, case twins) are ported from
//! FluidAudio (Apache-2.0, <https://github.com/FluidInference/FluidAudio>),
//! `ChunkProcessor.swift` and `AsrManager.swift`. No Core ML types here, so
//! everything is unit-testable.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::merge::Token;

/// SentencePiece word-boundary marker. The published vocabulary file has it
/// replaced by a plain space already; both forms are accepted.
const WORD_BOUNDARY: char = '\u{2581}';

/// Number of real pieces (ids 0..=8191). Id 8192 is blank and has no piece.
pub(super) const VOCAB_SIZE: usize = 8192;

const NO_TWIN: u32 = u32::MAX;

pub(super) struct Vocab {
    pieces: Vec<String>,
    starts_word: Vec<bool>,
    punctuation: Vec<bool>,
    /// Canonical id shared by pieces that differ only by case, else `NO_TWIN`.
    case_canonical: Vec<u32>,
}

impl Vocab {
    /// Read `parakeet_vocab.json`: one JSON object mapping the decimal token
    /// id to its piece. Every id below the blank id must be present.
    pub(super) fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading vocabulary {}", path.display()))?;
        let map: HashMap<String, String> = serde_json::from_str(&text)
            .with_context(|| format!("parsing vocabulary {}", path.display()))?;
        let mut pieces = vec![None; VOCAB_SIZE];
        for (key, piece) in map {
            let id: usize = key
                .parse()
                .with_context(|| format!("vocabulary key {key:?} is not a token id"))?;
            if id < VOCAB_SIZE {
                pieces[id] = Some(piece);
            }
        }
        let missing = pieces.iter().filter(|piece| piece.is_none()).count();
        if missing > 0 {
            bail!(
                "vocabulary {} is missing {missing} of {VOCAB_SIZE} token ids",
                path.display()
            );
        }
        Ok(Self::from_pieces(pieces.into_iter().flatten().collect()))
    }

    /// Build from pieces indexed by token id.
    pub(super) fn from_pieces(pieces: Vec<String>) -> Self {
        let starts_word = pieces.iter().map(|piece| is_word_start(piece)).collect();
        let punctuation = pieces
            .iter()
            .map(|piece| !piece.is_empty() && piece.chars().all(is_punctuation_or_symbol))
            .collect();

        // Pieces that differ only by case share a canonical id: the all
        // lower-case piece if there is one, else the smallest id.
        let mut groups: HashMap<String, Vec<u32>> = HashMap::new();
        for (id, piece) in pieces.iter().enumerate() {
            groups
                .entry(piece.to_lowercase())
                .or_default()
                .push(id as u32);
        }
        let mut case_canonical = vec![NO_TWIN; pieces.len()];
        for (folded, ids) in &groups {
            if ids.len() < 2 {
                continue;
            }
            let canonical = ids
                .iter()
                .copied()
                .find(|&id| pieces[id as usize] == *folded)
                .or_else(|| ids.iter().copied().min())
                .unwrap_or(NO_TWIN);
            for &id in ids {
                case_canonical[id as usize] = canonical;
            }
        }

        Self {
            pieces,
            starts_word,
            punctuation,
            case_canonical,
        }
    }

    pub(super) fn piece(&self, id: u32) -> &str {
        self.pieces.get(id as usize).map_or("", String::as_str)
    }

    /// The piece begins a new word (leading space or U+2581).
    pub(super) fn starts_word(&self, id: u32) -> bool {
        self.starts_word.get(id as usize).copied().unwrap_or(false)
    }

    /// The piece is made of punctuation or symbol characters only.
    pub(super) fn is_punctuation(&self, id: u32) -> bool {
        self.punctuation.get(id as usize).copied().unwrap_or(false)
    }

    /// A seam may be spliced in front of this piece without gluing two words
    /// together: it starts a word or is pure punctuation.
    pub(super) fn is_splice_safe(&self, id: u32) -> bool {
        self.starts_word(id) || self.is_punctuation(id)
    }

    /// Same piece, or the same piece up to case ("Meeting" / "meeting").
    pub(super) fn ids_match(&self, left: u32, right: u32) -> bool {
        if left == right {
            return true;
        }
        let twin = |id: u32| {
            self.case_canonical
                .get(id as usize)
                .copied()
                .filter(|&canonical| canonical != NO_TWIN)
        };
        matches!((twin(left), twin(right)), (Some(a), Some(b)) if a == b)
    }

    /// Join the pieces in order. No case change, no text normalization: the
    /// model writes its own punctuation and capitals.
    pub(super) fn text(&self, tokens: &[Token]) -> String {
        let mut text = String::new();
        for token in tokens {
            let piece = self.piece(token.id);
            if piece.is_empty() || piece == "<unk>" {
                continue;
            }
            text.push_str(piece);
        }
        text.replace(WORD_BOUNDARY, " ").trim().to_string()
    }
}

pub(super) fn is_word_start(piece: &str) -> bool {
    piece.starts_with(WORD_BOUNDARY) || piece.starts_with(' ')
}

/// The piece without its one leading word-boundary marker.
pub(super) fn strip_word_boundary(piece: &str) -> &str {
    piece
        .strip_prefix(WORD_BOUNDARY)
        .or_else(|| piece.strip_prefix(' '))
        .unwrap_or(piece)
}

/// Stand-in for Foundation's `punctuationCharacters` + `symbols` character
/// sets (Unicode categories P* and S*), without a Unicode category table:
/// anything that is not a letter, digit, whitespace or control character.
/// Checked against every piece of the shipped vocabulary: both rules pick the
/// same 18 punctuation-only pieces. They differ only on combining marks, which
/// this treats as punctuation and Foundation does not.
pub(super) fn is_punctuation_or_symbol(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab(pieces: &[&str]) -> Vocab {
        Vocab::from_pieces(pieces.iter().map(|piece| piece.to_string()).collect())
    }

    #[test]
    fn classes_follow_the_piece_text() {
        let v = vocab(&[
            "<unk>",
            " the",
            "ing",
            ".",
            " The",
            "\u{2581}cat",
            "$",
            " ,",
        ]);
        assert!(v.starts_word(1) && v.starts_word(5));
        assert!(!v.starts_word(2) && !v.starts_word(3));
        assert!(v.is_punctuation(3) && v.is_punctuation(6));
        assert!(!v.is_punctuation(7), "a space is not punctuation");
        assert!(v.is_splice_safe(1) && v.is_splice_safe(3) && !v.is_splice_safe(2));
        assert!(!v.is_splice_safe(99), "unknown ids are never safe");
    }

    #[test]
    fn case_twins_match_and_strangers_do_not() {
        let v = vocab(&[" the", " The", " THE", " cat", "ing"]);
        assert!(v.ids_match(0, 1) && v.ids_match(1, 2));
        assert!(v.ids_match(3, 3));
        assert!(!v.ids_match(0, 3) && !v.ids_match(3, 4));
    }

    #[test]
    fn text_joins_pieces_and_drops_unknowns() {
        let v = vocab(&["<unk>", " the", "\u{2581}cat", "s", "."]);
        let tokens: Vec<Token> = [1u32, 0, 2, 3, 4, 77]
            .iter()
            .map(|&id| Token {
                id,
                frame: 0,
                prob: 1.0,
                duration: 0,
            })
            .collect();
        assert_eq!(v.text(&tokens), "the cats.");
    }
}
