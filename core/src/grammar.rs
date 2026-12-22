// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Grammar's generic half (`doc/grammar.md`): what a finding is and the [`Checker`] a checker is
//! handed in through, as spelling's [`crate::spell::Lexicon`] is. An application decides what a
//! paragraph is and which of its ranges are not prose; `grind-grammar` holds the checker.

use std::ops::Range;

/// What kind of finding it is, which decides how it is underlined (`doc/grammar.md` decision 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Grammar,
    Punctuation,
    Typography,
    Style,
}

impl Kind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Grammar => "grammar",
            Kind::Punctuation => "punctuation",
            Kind::Typography => "typography",
            Kind::Style => "style",
        }
    }
}

/// One thing a checker found in a paragraph. `range` counts characters into the paragraph's text;
/// an empty replacement means "delete it".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub range: Range<usize>,
    /// Stable enough to be ignored by name: `builtin:repeated-word`.
    pub rule: String,
    pub kind: Kind,
    pub message: String,
    pub replacements: Vec<String>,
    /// Where the rule is explained, when the checker says.
    pub url: Option<String>,
}

/// One paragraph to check: its text, the character ranges that are not prose (a link, a run of
/// code), and its language as a BCP 47 tag when known.
#[derive(Clone, Copy, Debug)]
pub struct Paragraph<'a> {
    pub text: &'a str,
    pub skip: &'a [Range<usize>],
    pub language: Option<&'a str>,
}

/// A grammar checker. `Send + Sync` because an `App` holds one behind its lock.
pub trait Checker: Send + Sync {
    /// Every finding in `paragraph`, in any order.
    fn check(&self, paragraph: &Paragraph<'_>) -> Vec<Finding>;
}

/// `findings` less any that touch a range of `skip`, sorted by where they start.
#[must_use]
pub fn outside(mut findings: Vec<Finding>, skip: &[Range<usize>]) -> Vec<Finding> {
    findings.retain(|f| {
        !skip
            .iter()
            .any(|s| s.start < f.range.end && f.range.start < s.end)
    });
    findings.sort_by_key(|f| (f.range.start, f.range.end));
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(range: Range<usize>) -> Finding {
        Finding {
            range,
            rule: "builtin:test".into(),
            kind: Kind::Grammar,
            message: String::new(),
            replacements: Vec::new(),
            url: None,
        }
    }

    #[test]
    fn a_finding_touching_a_skipped_range_is_dropped_and_the_rest_sorted() {
        let skip: Vec<Range<usize>> = std::iter::once(5..9).collect();
        let kept = outside(vec![at(10..12), at(0..3), at(4..7)], &skip);
        let ranges: Vec<_> = kept.into_iter().map(|f| f.range).collect();
        assert_eq!(ranges, [0..3, 10..12], "4..7 overlaps 5..9");
        // An empty finding (a missing space) at a skipped range's edge is outside it.
        let edge = outside(vec![at(9..9)], &skip);
        assert_eq!(edge.len(), 1);
        assert_eq!(
            outside(vec![at(3..5)], &skip).len(),
            1,
            "ends where the skip starts"
        );
    }

    #[test]
    fn a_kind_is_named_as_a_setting_names_it() {
        assert_eq!(
            [
                Kind::Grammar,
                Kind::Punctuation,
                Kind::Typography,
                Kind::Style
            ]
            .map(Kind::as_str),
            ["grammar", "punctuation", "typography", "style"]
        );
    }
}
