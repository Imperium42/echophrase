// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Merging the token sequences of overlapping windows into one.
//!
//! Ported from FluidAudio (Apache-2.0,
//! <https://github.com/FluidInference/FluidAudio>): `mergeChunks`,
//! `mergeUsingMatches`, `mergeByMidpoint`, `enforceMonotonicTimestamps` and
//! `collapseSeamWordDuplicates` in `ChunkProcessor.swift`, and the matchers
//! in `SequenceMatcher.swift`. Translated from Swift to Rust and modified.
//!
//! Two neighbouring windows both decode the 2 s they share, each from a fresh
//! decoder state, so the shared words come out twice. The only thing linking
//! the two sequences is each token's id and its global encoder frame. The
//! merge finds the tokens both windows agree on and splices there:
//!
//! 1. no shared speech: concatenate;
//! 2. the longest run of consecutive matching tokens, if it covers at least
//!    half of the left window's overlap tokens;
//! 3. else the longest common subsequence;
//! 4. else cut both at the midpoint in time.
//!
//! Pure functions: no Core ML types.

use super::vocab::{self, Vocab};

/// Seconds per encoder frame.
const FRAME_SECONDS: f64 = 0.08;
/// Audio two windows share, and the reach of the overlap search.
const OVERLAP_SECONDS: f64 = 2.0;
/// Two copies of a token must start less than this far apart to be the same.
const MATCH_TOLERANCE_SECONDS: f64 = OVERLAP_SECONDS / 2.0;
/// Frames into its own window after which a token's timing is trusted.
const SEAM_TIMING_HEAD_GUARD_FRAMES: i64 = 6;
/// Adjacent case-only duplicates are collapsed within this many frames (2 s).
const SEAM_DUPLICATE_FRAMES: usize = 25;

/// How early a window may time the words at its very end.
const EARLY_EMISSION_FRAMES: usize = 2;

/// One decoded token.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Token {
    pub id: u32,
    /// Global encoder frame (80 ms each) where the model decided on it.
    pub frame: usize,
    /// Softmax probability of the token, 0..=1.
    pub prob: f32,
    /// Frames the model advanced after it.
    pub duration: u8,
}

impl Token {
    fn start(&self) -> f64 {
        self.frame as f64 * FRAME_SECONDS
    }

    fn end(&self) -> f64 {
        self.start() + FRAME_SECONDS
    }
}

/// Frame extents of the two windows either side of a seam, for choosing which
/// copy of a matched token supplies its timestamp.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seam {
    /// Global frame where the left window's audio ends.
    pub left_end_frame: usize,
    /// Global frame of the right window's first decoded frame.
    pub right_decode_start_frame: usize,
}

/// Merge the tokens decoded so far (`left`) with the next window's (`right`).
pub(super) fn merge_windows(
    left: &[Token],
    right: &[Token],
    vocab: &Vocab,
    seam: Option<Seam>,
) -> Vec<Token> {
    let (Some(left_last), Some(right_first)) = (left.last(), right.first()) else {
        return if left.is_empty() {
            right.to_vec()
        } else {
            left.to_vec()
        };
    };
    let left_end = left_last.end();
    let right_start = right_first.start();

    // No shared speech, unless both windows heard the same words there and the
    // left one timed them early.
    if left_end <= right_start {
        let end = left.len() - repeated_at_seam(left, right, vocab, seam);
        return join_at_pause(&left[..end], right, vocab);
    }

    // Only marks flushed at the left window's last frame reach into the right
    // window, and the right window's first word is too far from the left's
    // last word to be the same audio: drop those marks and join.
    let last_word = left.iter().rposition(|t| !vocab.is_punctuation(t.id));
    let first_word = right.iter().find(|t| !vocab.is_punctuation(t.id));
    if let (Some(last_word), Some(first_word)) = (last_word, first_word) {
        let mut end = left.len();
        while end > last_word + 1 && left[end - 1].end() > right_start {
            end -= 1;
        }
        if end < left.len()
            && left[end - 1].end() <= right_start
            && first_word.start() - left[last_word].end() >= MATCH_TOLERANCE_SECONDS
        {
            return join_at_pause(&left[..end], right, vocab);
        }
    }

    // Tokens of each side that can lie in the shared audio (original indices).
    let overlap_left: Vec<usize> = (0..left.len())
        .filter(|&i| left[i].end() > right_start - OVERLAP_SECONDS)
        .collect();
    let overlap_right: Vec<usize> = (0..right.len())
        .filter(|&i| right[i].start() < left_end + OVERLAP_SECONDS)
        .collect();
    if overlap_left.len() < 2 || overlap_right.len() < 2 {
        return merge_by_midpoint(left, right, left_end, right_start, vocab);
    }

    let matches = |l: usize, r: usize| {
        let (l, r) = (&left[overlap_left[l]], &right[overlap_right[r]]);
        vocab.ids_match(l.id, r.id) && (l.start() - r.start()).abs() < MATCH_TOLERANCE_SECONDS
    };
    let to_original = |pairs: Vec<(usize, usize)>| -> Vec<(usize, usize)> {
        pairs
            .into_iter()
            .map(|(l, r)| (overlap_left[l], overlap_right[r]))
            .collect()
    };

    let run = longest_contiguous_run(overlap_left.len(), overlap_right.len(), &matches);
    if run.len() >= (overlap_left.len() / 2).max(1) {
        return merge_using_matches(&to_original(run), left, right, vocab, seam);
    }

    let lcs = longest_common_subsequence(overlap_left.len(), overlap_right.len(), &matches);
    if lcs.is_empty() {
        return merge_by_midpoint(left, right, left_end, right_start, vocab);
    }
    merge_using_matches(&to_original(lcs), left, right, vocab, seam)
}

/// How many tokens at the end of `left` are the same audio as the start of
/// `right`, for windows whose timings do not overlap. Emission runs early in
/// the tail of a window, so the left copy of a word can end right where the
/// right copy starts. The two are one word when the right copy starts sooner
/// after the left one than the word takes to say (give or take the timing
/// error): someone who repeats a word has to finish it first.
fn repeated_at_seam(left: &[Token], right: &[Token], vocab: &Vocab, seam: Option<Seam>) -> usize {
    // The left window has to have heard where the right copy starts: two words
    // there would have given it two.
    if seam.is_none_or(|seam| right[0].frame >= seam.left_end_frame) {
        return 0;
    }
    let marks = left
        .iter()
        .rev()
        .take_while(|t| vocab.is_punctuation(t.id))
        .count();
    let words = &left[..left.len() - marks];
    (1..=words.len().min(right.len()))
        .rev()
        .find(|&len| {
            let (ours, theirs) = (&words[words.len() - len..], &right[..len]);
            let last = theirs[len - 1];
            let spoken = last.frame + usize::from(last.duration) - theirs[0].frame.min(last.frame);
            vocab.starts_word(theirs[0].id)
                && right
                    .get(len)
                    .is_none_or(|next| vocab.starts_word(next.id) || vocab.is_punctuation(next.id))
                && theirs[0].frame.saturating_sub(ours[0].frame) < spoken + EARLY_EMISSION_FRAMES
                && ours
                    .iter()
                    .zip(theirs)
                    .all(|(a, b)| vocab.ids_match(a.id, b.id))
        })
        .map_or(0, |len| len + marks)
}

/// `left + right` for windows that share no speech. A mark both windows
/// closed the same pause with is kept once.
fn join_at_pause(left: &[Token], right: &[Token], vocab: &Vocab) -> Vec<Token> {
    let same_mark = matches!(
        (left.last(), right.first()),
        (Some(last), Some(first)) if last.id == first.id && vocab.is_punctuation(first.id)
    );
    let mut joined = left.to_vec();
    joined.extend_from_slice(&right[usize::from(same_mark)..]);
    joined
}

/// The first strictly longest run of consecutive matches, as index pairs.
fn longest_contiguous_run(
    left_len: usize,
    right_len: usize,
    matches: &impl Fn(usize, usize) -> bool,
) -> Vec<(usize, usize)> {
    let mut best = (0usize, 0usize, 0usize);
    for i in 0..left_len {
        for j in 0..right_len {
            let mut len = 0;
            while i + len < left_len && j + len < right_len && matches(i + len, j + len) {
                len += 1;
            }
            if len > best.2 {
                best = (i, j, len);
            }
        }
    }
    (0..best.2).map(|k| (best.0 + k, best.1 + k)).collect()
}

/// Longest common subsequence under `matches`, as ascending index pairs.
fn longest_common_subsequence(
    left_len: usize,
    right_len: usize,
    matches: &impl Fn(usize, usize) -> bool,
) -> Vec<(usize, usize)> {
    let mut table = vec![vec![0u32; right_len + 1]; left_len + 1];
    for i in 1..=left_len {
        for j in 1..=right_len {
            table[i][j] = if matches(i - 1, j - 1) {
                table[i - 1][j - 1] + 1
            } else {
                table[i - 1][j].max(table[i][j - 1])
            };
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (left_len, right_len);
    while i > 0 && j > 0 {
        if matches(i - 1, j - 1) {
            pairs.push((i - 1, j - 1));
            i -= 1;
            j -= 1;
        } else if table[i - 1][j] > table[i][j - 1] {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    pairs.reverse();
    pairs
}

/// Splice `left` and `right` at the matched tokens. `pairs` are (left index,
/// right index), ascending, at least one.
fn merge_using_matches(
    pairs: &[(usize, usize)],
    left: &[Token],
    right: &[Token],
    vocab: &Vocab,
    seam: Option<Seam>,
) -> Vec<Token> {
    let (Some(&(first_left, _)), Some(&(last_left, last_right))) = (pairs.first(), pairs.last())
    else {
        return left.to_vec();
    };

    // Both windows decoded each matched token. Identity (piece, casing,
    // confidence) stays with the left copy, which had real left context. Its
    // timing sits in the tail of the left window, where emission runs early:
    // once the right copy is clear of its own window's head its timing is the
    // better one, and inside the head the copy farther from its window's edge
    // wins.
    let resolved: Vec<Token> = pairs
        .iter()
        .map(|&(l, r)| {
            let mut merged = left[l];
            if let Some(seam) = seam {
                let copy = right[r];
                let into_right_head = copy.frame as i64 - seam.right_decode_start_frame as i64;
                let from_left_tail = seam.left_end_frame as i64 - merged.frame as i64;
                if into_right_head >= SEAM_TIMING_HEAD_GUARD_FRAMES
                    || into_right_head > from_left_tail
                {
                    merged.frame = copy.frame;
                    merged.duration = copy.duration;
                }
            }
            merged
        })
        .collect();

    let mut result = left[..first_left].to_vec();
    for (k, &(l, r)) in pairs.iter().enumerate() {
        result.push(resolved[k]);
        let Some(&(next_l, next_r)) = pairs.get(k + 1) else {
            continue;
        };
        // Unmatched tokens between two matches: take the longer side, the
        // left one on a tie.
        let gap_left = &left[l + 1..next_l.max(l + 1)];
        let gap_right = &right[r + 1..next_r.max(r + 1)];
        let from_right = gap_right.len() > gap_left.len();
        let gap = if from_right { gap_right } else { gap_left };
        if seam.is_some() {
            // The matches either side may have moved to the right window's
            // clock: left tokens move with the match before them, and every
            // gap token is held between its neighbours.
            let shift = if from_right {
                0
            } else {
                resolved[k].frame as i64 - left[l].frame as i64
            };
            let lower = resolved[k].frame as i64;
            let upper = resolved[k + 1].frame as i64;
            result.extend(gap.iter().map(|token| Token {
                frame: (token.frame as i64 + shift).max(lower).min(upper).max(0) as usize,
                ..*token
            }));
        } else {
            result.extend_from_slice(gap);
        }
    }

    let tail = &right[last_right + 1..];
    let Some(first_tail) = tail.first() else {
        return result;
    };
    if vocab.is_splice_safe(first_tail.id) {
        result.extend_from_slice(tail);
        return result;
    }

    // The splice lands in the middle of a word. Re-splice at a word boundary
    // so exactly one window spells the seam word.
    let word_start = (0..=last_right)
        .rev()
        .find(|&i| vocab.is_splice_safe(right[i].id));
    let seam_word = result.iter().rposition(|t| vocab.is_splice_safe(t.id));
    if let (Some(word_start), Some(seam_word)) = (word_start, seam_word) {
        // The right window heard the seam word from its start: take its
        // spelling of the whole word.
        result.truncate(seam_word);
        result.extend_from_slice(&right[word_start..]);
    } else {
        // The right window begins mid-word: the left window owns the seam
        // word, and the right one resumes at its next word.
        result.extend(
            left[last_left + 1..]
                .iter()
                .take_while(|t| !vocab.is_splice_safe(t.id)),
        );
        match tail.iter().position(|t| vocab.is_splice_safe(t.id)) {
            Some(resume) => result.extend_from_slice(&tail[resume..]),
            // No word start in the tail: a possible glue beats a dropped word.
            None => result.extend_from_slice(tail),
        }
    }
    result
}

/// No token matched: cut both sides at the midpoint of the overlap in time,
/// then let the left side finish its word and start the right side on one.
fn merge_by_midpoint(
    left: &[Token],
    right: &[Token],
    left_end: f64,
    right_start: f64,
    vocab: &Vocab,
) -> Vec<Token> {
    let cutoff = (left_end + right_start) / 2.0;
    let first_at_or_after = |tokens: &[Token]| {
        tokens
            .iter()
            .position(|t| t.start() >= cutoff)
            .unwrap_or(tokens.len())
    };
    let mut left_cut = first_at_or_after(left);
    let mut right_cut = first_at_or_after(right);

    if left_cut > 0 {
        while left_cut < left.len() && !vocab.is_splice_safe(left[left_cut].id) {
            left_cut += 1;
        }
    }
    // Move the right cut to a word start only if there is one ahead; else the
    // whole right window would be thrown away.
    if let Some(ahead) = right[right_cut..]
        .iter()
        .position(|t| vocab.is_splice_safe(t.id))
    {
        right_cut += ahead;
    }

    let mut merged = left[..left_cut].to_vec();
    merged.extend_from_slice(&right[right_cut..]);
    merged
}

/// Make frames non-decreasing WITHOUT reordering. The merged order is the
/// text order; frames are metadata that can step back across a seam. Sorting
/// by frame instead would scramble subwords that share a frame.
pub(super) fn enforce_monotonic_frames(tokens: &mut [Token]) {
    let mut latest = 0usize;
    for token in tokens {
        if token.frame < latest {
            token.frame = latest;
        } else {
            latest = token.frame;
        }
    }
}

/// Drop an adjacent case-only duplicate of a seam word ("have Have a"), left
/// when one window took the word for a sentence start. Keeps the lower-case
/// copy when exactly the later one is lower-case, else the earlier one.
pub(super) fn collapse_seam_word_duplicates(tokens: Vec<Token>, vocab: &Vocab) -> Vec<Token> {
    if tokens.len() < 2 {
        return tokens;
    }

    struct Word {
        first: usize,
        len: usize,
        core: String,
        ends_sentence: bool,
    }

    let mut words: Vec<Word> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        match words.last_mut() {
            Some(word) if !vocab.starts_word(token.id) => word.len += 1,
            _ => words.push(Word {
                first: index,
                len: 1,
                core: String::new(),
                ends_sentence: false,
            }),
        }
    }
    for word in &mut words {
        let text: String = tokens[word.first..word.first + word.len]
            .iter()
            .map(|t| vocab::strip_word_boundary(vocab.piece(t.id)))
            .collect();
        word.ends_sentence = text.chars().last().is_some_and(|c| ".?!:".contains(c));
        word.core = text
            .trim_matches(|c: char| vocab::is_punctuation_or_symbol(c) || c.is_whitespace())
            .to_string();
    }

    let mut keep = vec![true; words.len()];
    let mut last_kept: Option<usize> = None;
    for index in 0..words.len() {
        let Some(previous_index) = last_kept else {
            last_kept = Some(index);
            continue;
        };
        let (previous, current) = (&words[previous_index], &words[index]);
        let current_lower = current.core.to_lowercase();
        let previous_lower = previous.core.to_lowercase();
        let is_duplicate = !previous.core.is_empty()
            && !current.core.is_empty()
            && previous.core != current.core
            && previous_lower == current_lower
            && current.core.chars().next().is_some_and(char::is_alphabetic)
            && !previous.ends_sentence
            && tokens[current.first]
                .frame
                .saturating_sub(tokens[previous.first].frame)
                <= SEAM_DUPLICATE_FRAMES;
        if !is_duplicate {
            last_kept = Some(index);
        } else if current.core == current_lower && previous.core != previous_lower {
            keep[previous_index] = false;
            last_kept = Some(index);
        } else {
            keep[index] = false;
        }
    }

    if keep.iter().all(|&kept| kept) {
        return tokens;
    }
    words
        .iter()
        .zip(&keep)
        .filter(|&(_, &kept)| kept)
        .flat_map(|(word, _)| tokens[word.first..word.first + word.len].iter().copied())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny vocabulary: every test word is one word-starting piece, plus a
    /// few continuation pieces, marks and case twins.
    const PIECES: &[&str] = &[
        "<unk>",
        " alpha",
        " bravo",
        " charlie",
        " delta",
        " echo",
        " foxtrot",
        " golf",
        " hotel",
        " india",
        " juliet",
        " kilo",
        " lima",
        " mike",
        " november",
        " oscar",
        " papa",
        ".",
        ",",
        "ing",
        "s",
        " Have",
        " have",
        " a",
        " x",
        " y",
        " z",
        "ly",
    ];

    fn vocab() -> Vocab {
        Vocab::from_pieces(PIECES.iter().map(|piece| piece.to_string()).collect())
    }

    fn id(piece: &str) -> u32 {
        PIECES
            .iter()
            .position(|p| *p == piece || p.strip_prefix(' ') == Some(piece))
            .unwrap_or_else(|| panic!("no piece {piece:?}")) as u32
    }

    /// Tokens from (piece, frame) pairs.
    fn tokens(items: &[(&str, usize)]) -> Vec<Token> {
        items
            .iter()
            .map(|&(piece, frame)| Token {
                id: id(piece),
                frame,
                prob: 0.9,
                duration: 1,
            })
            .collect()
    }

    fn text(tokens: &[Token]) -> String {
        vocab().text(tokens)
    }

    /// Window geometry of a plain seam: left window is frames 0..187, the
    /// right one starts at frame 162.
    const SEAM: Option<Seam> = Some(Seam {
        left_end_frame: 187,
        right_decode_start_frame: 162,
    });

    fn left_window() -> Vec<Token> {
        tokens(&[
            ("alpha", 100),
            ("bravo", 120),
            ("charlie", 140),
            ("delta", 160),
            ("echo", 165),
            ("foxtrot", 170),
            ("golf", 175),
            ("hotel", 180),
            ("india", 185),
        ])
    }

    #[test]
    fn empty_sides_pass_the_other_through() {
        let v = vocab();
        let left = left_window();
        assert_eq!(merge_windows(&left, &[], &v, SEAM), left);
        assert_eq!(merge_windows(&[], &left, &v, SEAM), left);
        assert!(merge_windows(&[], &[], &v, SEAM).is_empty());
    }

    /// The left window's audio ends at frame 312, the right one's starts at 306.
    const EARLY_SEAM: Option<Seam> = Some(Seam {
        left_end_frame: 312,
        right_decode_start_frame: 306,
    });

    #[test]
    fn a_word_timed_early_by_the_left_window_is_kept_once() {
        // From a real recording: "Thanks" at frame 304 in the left window and
        // at 308 in the right one came out as "Thanks Thanks".
        let left = tokens(&[("hotel", 301), (".", 303), ("x", 304), ("ly", 307)]);
        let mut right = tokens(&[("x", 308), ("ly", 311), ("alpha", 313)]);
        right[1].duration = 2;
        let merged = merge_windows(&left, &right, &vocab(), EARLY_SEAM);
        assert_eq!(text(&merged), "hotel. xly alpha");

        // The same seam in a longer recording: one frame later, one shorter.
        let later = tokens(&[("x", 309), ("ly", 312), ("alpha", 313)]);
        let merged = merge_windows(&left, &later, &vocab(), EARLY_SEAM);
        assert_eq!(text(&merged), "hotel. xly alpha");

        // A mark the left window closed its copy with goes with it.
        let mut marked = left;
        marked.extend(tokens(&[(",", 307)]));
        let merged = merge_windows(&marked, &right, &vocab(), EARLY_SEAM);
        assert_eq!(text(&merged), "hotel. xly alpha");
    }

    #[test]
    fn a_word_really_said_twice_at_a_seam_stays() {
        // The second copy starts after the first one had time to be said.
        let left = tokens(&[("hotel", 295), ("alpha", 300)]);
        let mut right = tokens(&[("alpha", 306), ("bravo", 311)]);
        right[0].duration = 4;
        let merged = merge_windows(&left, &right, &vocab(), EARLY_SEAM);
        assert_eq!(text(&merged), "hotel alpha alpha bravo");
    }

    #[test]
    fn exact_overlap_keeps_every_word_once() {
        // The right window re-decodes echo..india identically, then goes on.
        let right = tokens(&[
            ("echo", 165),
            ("foxtrot", 170),
            ("golf", 175),
            ("hotel", 180),
            ("india", 185),
            ("juliet", 190),
            ("kilo", 200),
        ]);
        let merged = merge_windows(&left_window(), &right, &vocab(), SEAM);
        assert_eq!(
            text(&merged),
            "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo"
        );
    }

    #[test]
    fn overlap_with_shifted_timing_still_matches() {
        // Each window's clock differs by a few frames at the seam.
        let right = tokens(&[
            ("echo", 163),
            ("foxtrot", 168),
            ("golf", 177),
            ("hotel", 182),
            ("india", 187),
            ("juliet", 192),
        ]);
        let merged = merge_windows(&left_window(), &right, &vocab(), SEAM);
        assert_eq!(
            text(&merged),
            "alpha bravo charlie delta echo foxtrot golf hotel india juliet"
        );
        // Frames never step back after the clamp.
        let mut clamped = merged.clone();
        enforce_monotonic_frames(&mut clamped);
        assert!(
            clamped
                .windows(2)
                .all(|pair| pair[0].frame <= pair[1].frame)
        );
        assert_eq!(text(&clamped), text(&merged), "the clamp never reorders");
    }

    #[test]
    fn left_window_cut_off_before_its_end() {
        // The left window lost its last words (they ran past its end); the
        // right window has them.
        let left = &left_window()[..7]; // ... foxtrot golf
        let right = tokens(&[
            ("foxtrot", 170),
            ("golf", 175),
            ("hotel", 180),
            ("india", 185),
            ("juliet", 190),
        ]);
        let merged = merge_windows(left, &right, &vocab(), SEAM);
        assert_eq!(
            text(&merged),
            "alpha bravo charlie delta echo foxtrot golf hotel india juliet"
        );
    }

    #[test]
    fn partial_match_uses_the_common_subsequence() {
        // The windows disagree on two words inside the overlap, so there is
        // no long run: echo [foxtrot|x] golf [hotel|y] india. The agreed
        // tokens anchor the splice and each disputed slot is filled once.
        let right = tokens(&[
            ("echo", 165),
            ("x", 170),
            ("golf", 175),
            ("y", 180),
            ("india", 185),
            ("juliet", 190),
        ]);
        let left = left_window();
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        // Equal-length gaps go to the left window.
        assert_eq!(
            text(&merged),
            "alpha bravo charlie delta echo foxtrot golf hotel india juliet"
        );
        assert_eq!(merged.len(), 10, "nothing doubled, nothing lost");
    }

    #[test]
    fn partial_match_takes_the_longer_gap_from_the_right() {
        // The left window missed a word the right one heard between two
        // agreed tokens.
        let left = tokens(&[
            ("alpha", 150),
            ("x", 158),
            ("echo", 165),
            ("golf", 175),
            ("y", 180),
            ("india", 185),
        ]);
        let right = tokens(&[
            ("z", 163),
            ("echo", 165),
            ("foxtrot", 170),
            ("golf", 175),
            ("hotel", 180),
            ("india", 185),
            ("juliet", 190),
        ]);
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        assert_eq!(text(&merged), "alpha x echo foxtrot golf y india juliet");
    }

    #[test]
    fn no_match_splits_at_the_midpoint() {
        // Same stretch of audio, but no token in common.
        let left = tokens(&[
            ("alpha", 150),
            ("bravo", 160),
            ("charlie", 170),
            ("delta", 180),
        ]);
        let right = tokens(&[
            ("x", 164),
            ("y", 172),
            ("z", 178),
            ("kilo", 190),
            ("lima", 200),
        ]);
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        // left ends at 181 frames, right starts at 164: cutoff is frame 172.5.
        // Left keeps what starts before it, right what starts after it.
        assert_eq!(text(&merged), "alpha bravo charlie z kilo lima");
        let mut ids: Vec<u32> = merged.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), merged.len(), "no token twice");
    }

    #[test]
    fn midpoint_does_not_cut_a_word_in_half() {
        // The cutoff (frame 172.5) falls inside "charlie"+"s" on the left and
        // before a continuation piece on the right.
        let left = tokens(&[("alpha", 150), ("charlie", 172), ("s", 173), ("delta", 180)]);
        let right = tokens(&[("x", 164), ("ly", 174), ("kilo", 190)]);
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        assert_eq!(text(&merged), "alpha charlies kilo");
    }

    #[test]
    fn disjoint_windows_are_concatenated() {
        let left = tokens(&[("alpha", 100), ("bravo", 120), (".", 121)]);
        let right = tokens(&[("charlie", 170), ("delta", 180)]);
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        assert_eq!(text(&merged), "alpha bravo. charlie delta");
    }

    #[test]
    fn a_mark_both_windows_flushed_is_kept_once() {
        let left = tokens(&[("alpha", 100), ("bravo", 120), (".", 130)]);
        let right = tokens(&[(".", 140), ("charlie", 170)]);
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        assert_eq!(text(&merged), "alpha bravo. charlie");
    }

    #[test]
    fn a_flushed_mark_reaching_into_the_right_window_is_dropped() {
        // The left window ended in a pause and flushed "." at its last frame
        // (186), after the right window's first token. The words are 2 s apart.
        let left = tokens(&[("alpha", 100), ("bravo", 150), (".", 186)]);
        let right = tokens(&[("charlie", 180), ("delta", 190)]);
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        assert_eq!(text(&merged), "alpha bravo charlie delta");
    }

    #[test]
    fn case_twins_anchor_a_seam() {
        // The right window took "have" for a sentence start.
        let left = tokens(&[
            ("alpha", 150),
            ("bravo", 160),
            ("have", 170),
            ("a", 175),
            ("golf", 180),
        ]);
        let right = tokens(&[("Have", 170), ("a", 175), ("golf", 180), ("hotel", 190)]);
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        assert_eq!(
            text(&merged),
            "alpha bravo have a golf hotel",
            "the left copy's casing wins"
        );
    }

    #[test]
    fn a_splice_in_mid_word_is_moved_to_a_word_start() {
        // The last agreed token is "golf"; the left window wrote "golf" and
        // the right one "golf"+"ing", so the right tail starts with a
        // continuation piece. The right window spells the whole seam word.
        let left = tokens(&[
            ("alpha", 150),
            ("echo", 165),
            ("foxtrot", 170),
            ("golf", 175),
        ]);
        let right = tokens(&[
            ("echo", 165),
            ("foxtrot", 170),
            ("golf", 175),
            ("ing", 176),
            ("hotel", 185),
        ]);
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        assert_eq!(text(&merged), "alpha echo foxtrot golfing hotel");
    }

    #[test]
    fn matched_tokens_take_the_right_clock_once_clear_of_its_head() {
        let left = tokens(&[
            ("alpha", 150),
            ("echo", 163),
            ("foxtrot", 170),
            ("golf", 175),
        ]);
        let right = tokens(&[
            ("echo", 165),
            ("foxtrot", 173),
            ("golf", 179),
            ("hotel", 185),
        ]);
        let merged = merge_windows(&left, &right, &vocab(), SEAM);
        let frames: Vec<usize> = merged.iter().map(|t| t.frame).collect();
        // echo: 3 frames into the right head, 24 from the left tail: left clock.
        // foxtrot: 11 frames in, golf: 17 frames in: right clock.
        assert_eq!(frames, [150, 163, 173, 179, 185]);
        let without = merge_windows(&left, &right, &vocab(), None);
        let frames: Vec<usize> = without.iter().map(|t| t.frame).collect();
        assert_eq!(frames, [150, 163, 170, 175, 185], "no seam, no retiming");
    }

    #[test]
    fn merging_many_windows_in_a_row_stays_clean() {
        // 40 words, one every 10 frames; windows of 187 frames every 162.
        let words = [
            "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india",
            "juliet", "kilo", "lima", "mike", "november", "oscar", "papa",
        ];
        let stream: Vec<(&str, usize)> = (0..80)
            .map(|i| (words[i % words.len()], 5 + i * 10))
            .collect();
        let v = vocab();
        let mut merged: Vec<Token> = Vec::new();
        let mut start = 0usize;
        let mut previous_end = 0usize;
        while start < 810 {
            let end = start + 187;
            // A window drops a word that starts in its last 2 frames, as the
            // decoder does for a token whose duration runs past the end.
            let window: Vec<(&str, usize)> = stream
                .iter()
                .copied()
                .filter(|&(_, frame)| frame >= start && frame + 2 < end)
                .collect();
            let seam = Seam {
                left_end_frame: previous_end,
                right_decode_start_frame: start,
            };
            merged = merge_windows(&merged, &tokens(&window), &v, Some(seam));
            previous_end = end;
            start += 162;
        }
        let expected: Vec<u32> = stream.iter().map(|&(piece, _)| id(piece)).collect();
        let got: Vec<u32> = merged.iter().map(|t| t.id).collect();
        assert_eq!(got, expected);
    }

    #[test]
    fn monotonic_clamp_raises_and_never_reorders() {
        let mut stream = tokens(&[
            ("alpha", 10),
            ("bravo", 14),
            ("charlie", 12),
            ("delta", 13),
            ("echo", 20),
        ]);
        enforce_monotonic_frames(&mut stream);
        let frames: Vec<usize> = stream.iter().map(|t| t.frame).collect();
        assert_eq!(frames, [10, 14, 14, 14, 20]);
        assert_eq!(text(&stream), "alpha bravo charlie delta echo");
    }

    #[test]
    fn case_only_seam_duplicates_collapse() {
        let v = vocab();
        let stream = tokens(&[
            ("alpha", 100),
            ("have", 110),
            ("Have", 112),
            ("a", 115),
            ("golf", 120),
        ]);
        assert_eq!(
            text(&collapse_seam_word_duplicates(stream, &v)),
            "alpha have a golf"
        );
        let stream = tokens(&[("alpha", 100), ("Have", 110), ("have", 112), ("a", 115)]);
        assert_eq!(
            text(&collapse_seam_word_duplicates(stream, &v)),
            "alpha have a",
            "the lower-case copy is kept"
        );
    }

    #[test]
    fn real_repeats_and_sentence_starts_are_left_alone() {
        let v = vocab();
        // The same word twice in the same case is speech, not a seam artifact.
        let stream = tokens(&[("have", 110), ("have", 112), ("a", 115)]);
        assert_eq!(
            text(&collapse_seam_word_duplicates(stream, &v)),
            "have have a"
        );
        // After a full stop the capital is a real sentence start.
        let stream = tokens(&[("have", 110), (".", 111), ("Have", 112), ("a", 115)]);
        assert_eq!(
            text(&collapse_seam_word_duplicates(stream, &v)),
            "have. Have a"
        );
        // Far apart in time: not from one seam.
        let stream = tokens(&[("have", 110), ("Have", 140), ("a", 145)]);
        assert_eq!(
            text(&collapse_seam_word_duplicates(stream, &v)),
            "have Have a"
        );
    }
}
