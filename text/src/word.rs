// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which word a position is in — what a double-click selects — and where the next one ends, for
//! Ctrl+Right.
//!
//! A word is a run of alphanumerics or underscores, joined across a single apostrophe between two
//! of them (`don't`, `l'eau`); a run of whitespace is one unit, so a double-click between words
//! selects the gap; anything else is a unit of one character. Not UAX #29, which needs a
//! segmentation table: the same answer for every script `char::is_alphanumeric` knows. A script
//! written without spaces (Thai) is one word per run.

/// The `[start, end)` character range of the unit containing the character at `offset`, or the one
/// before it when `offset` is at the end. `(0, 0)` for empty text.
#[must_use]
pub fn around(text: &str, offset: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return (0, 0);
    }
    let at = offset.min(chars.len() - 1);
    let class = |i: usize| unit(&chars, i);
    let here = class(at);
    if here == Unit::Other {
        return (at, at + 1);
    }
    let mut start = at;
    while start > 0 && class(start - 1) == here {
        start -= 1;
    }
    let mut end = at;
    while end < chars.len() && class(end) == here {
        end += 1;
    }
    (start, end)
}

/// Where Ctrl+Right lands from `offset`: the end of the current or next word. `None` when no word
/// is left, the cue to go on to the next block.
#[must_use]
pub(crate) fn next_end(text: &str, offset: usize) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let mut at = offset.min(chars.len());
    while at < chars.len() && unit(&chars, at) != Unit::Word {
        at += 1;
    }
    if at == chars.len() {
        return None;
    }
    while at < chars.len() && unit(&chars, at) == Unit::Word {
        at += 1;
    }
    Some(at)
}

/// Where Ctrl+Left lands from `offset`: the start of the current or previous word. `None` when
/// none is left — go to the previous block.
#[must_use]
pub(crate) fn previous_start(text: &str, offset: usize) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let mut at = offset.min(chars.len());
    while at > 0 && unit(&chars, at - 1) != Unit::Word {
        at -= 1;
    }
    if at == 0 {
        return None;
    }
    while at > 0 && unit(&chars, at - 1) == Unit::Word {
        at -= 1;
    }
    Some(at)
}

/// Where Ctrl+Right lands on Windows from `offset`: the start of the next word, a run of
/// punctuation counting as one, so `a, b` stops at the comma. `None` at the end — go on to the next
/// block.
#[must_use]
pub(crate) fn next_start(text: &str, offset: usize) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let mut at = offset.min(chars.len());
    if at == chars.len() {
        return None;
    }
    let here = unit(&chars, at);
    while at < chars.len() && unit(&chars, at) == here {
        at += 1;
    }
    while at < chars.len() && unit(&chars, at) == Unit::Space {
        at += 1;
    }
    Some(at)
}

/// Where Ctrl+Left lands on Windows from `offset`: the start of the word the caret is in or just
/// past, punctuation counting as a word. `None` only at the block's start.
#[must_use]
pub(crate) fn start_before(text: &str, offset: usize) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let mut at = offset.min(chars.len());
    if at == 0 {
        return None;
    }
    while at > 0 && unit(&chars, at - 1) == Unit::Space {
        at -= 1;
    }
    if at == 0 {
        return Some(0);
    }
    let here = unit(&chars, at - 1);
    while at > 0 && unit(&chars, at - 1) == here {
        at -= 1;
    }
    Some(at)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Unit {
    Word,
    Space,
    Other,
}

fn unit(chars: &[char], i: usize) -> Unit {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    match chars[i] {
        c if word(c) => Unit::Word,
        c if c.is_whitespace() => Unit::Space,
        // An apostrophe inside a word is part of it: `don't` is one word to anybody reading it.
        '\'' | '\u{2019}'
            if i > 0 && i + 1 < chars.len() && word(chars[i - 1]) && word(chars[i + 1]) =>
        {
            Unit::Word
        }
        _ => Unit::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(text: &str, offset: usize) -> &str {
        let (start, end) = around(text, offset);
        let from = text
            .char_indices()
            .nth(start)
            .map_or(text.len(), |(b, _)| b);
        let to = text.char_indices().nth(end).map_or(text.len(), |(b, _)| b);
        &text[from..to]
    }

    #[test]
    fn a_word_is_letters_and_digits_and_an_inner_apostrophe() {
        let text = "Don't panic, it's 42_000.";
        assert_eq!(pick(text, 0), "Don't");
        assert_eq!(
            pick(text, 3),
            "Don't",
            "the apostrophe itself is inside the word"
        );
        assert_eq!(pick(text, 8), "panic");
        assert_eq!(pick(text, 19), "42_000");
    }

    #[test]
    fn a_gap_is_one_unit_and_punctuation_is_one_character() {
        let text = "one   two, three";
        assert_eq!(pick(text, 4), "   ");
        assert_eq!(pick(text, 9), ",");
    }

    #[test]
    fn the_end_of_a_line_means_the_word_before_it() {
        assert_eq!(pick("naïve café", 10), "café");
        assert_eq!(pick("naïve café", 99), "café");
        assert_eq!(around("", 3), (0, 0));
    }

    /// Ctrl+Right and Ctrl+Left as a GNOME text field moves: to a word's end forward, its start
    /// back, `don't` one word.
    #[test]
    fn a_word_motion_stops_at_the_far_edge_of_each_word() {
        let text = "Don't panic, it's fine.";
        assert_eq!(next_end(text, 0), Some(5));
        assert_eq!(
            next_end(text, 5),
            Some(11),
            "past the space to the end of `panic`"
        );
        assert_eq!(next_end(text, 11), Some(17));
        assert_eq!(next_end(text, 22), None, "only a full stop left");
        assert_eq!(previous_start(text, 23), Some(18));
        assert_eq!(previous_start(text, 18), Some(13));
        assert_eq!(
            previous_start(text, 3),
            Some(0),
            "from inside a word, its start"
        );
        assert_eq!(
            start_before("so 'tis", 7),
            Some(4),
            "an apostrophe before a word is not in it"
        );
        assert_eq!(previous_start(text, 0), None);
        assert_eq!(previous_start("  ", 2), None);
        assert_eq!(next_end("ab", 0), Some(2), "a word that ends the text");
        assert_eq!(start_before("  ", 2), Some(0));
    }

    #[test]
    fn a_closing_quote_is_not_an_apostrophe() {
        assert_eq!(pick("'quoted'", 3), "quoted");
        assert_eq!(pick("'quoted'", 0), "'");
        assert_eq!(pick("dogs'", 4), "'");
        assert_eq!(pick("it' s", 2), "'");
    }

    /// Ctrl+Right and Ctrl+Left as Windows moves: to the next word's start forward, a run of
    /// punctuation a word of its own, counted in characters rather than bytes.
    #[test]
    fn windows_moves_to_word_starts() {
        let text = "the quick  brown";
        assert_eq!(next_start(text, 0), Some(4));
        assert_eq!(next_start(text, 4), Some(11), "two spaces, one step");
        assert_eq!(next_start(text, 11), Some(16), "up to the end");
        assert_eq!(next_start(text, 16), None, "and no further");
        assert_eq!(start_before(text, 16), Some(11));
        assert_eq!(start_before(text, 11), Some(4), "across both spaces");
        assert_eq!(start_before(text, 2), Some(0), "inside the first");
        assert_eq!(start_before(text, 0), None);
        assert_eq!(next_start("a, b", 0), Some(1));
        assert_eq!(next_start("a, b", 1), Some(3));
        assert_eq!(next_start("héllo wörld", 0), Some(6));
        assert_eq!(
            next_start("don't stop", 0),
            Some(6),
            "an inner apostrophe is the word's"
        );
    }
}
