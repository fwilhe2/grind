// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What merging two versions of a document made from a third is made of, whatever the document
//! (`doc/merge.md`): the two sides, what both of them changed, and what came of it.

use crate::odf::{Meta, MetaChanges};
use crate::tr_later;

/// One of the two versions being merged: `theirs` is the one the result is saved over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Mine,
    Theirs,
}

impl Side {
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Side::Mine => Side::Theirs,
            Side::Theirs => Side::Mine,
        }
    }
}

/// Something both versions changed, each its own way: asked about, never guessed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Clash {
    /// Where: an address in the document, or `document` for all of it.
    pub at: String,
    /// What it is about: `value`, `format`, `paragraph`, …
    pub what: String,
    /// What each version has there, a line each; none for something it took out.
    pub mine: Vec<String>,
    pub theirs: Vec<String>,
}

impl Clash {
    /// The clash as the other side sees it.
    #[must_use]
    pub fn flipped(self) -> Self {
        Clash {
            mine: self.theirs,
            theirs: self.mine,
            ..self
        }
    }
}

/// What a merge did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Everything both changed differently, settled or not.
    pub clashes: Vec<Clash>,
    /// Whether every clash was settled. Where one was not, nothing was changed.
    pub settled: bool,
    /// Whether the document is no longer theirs as it was.
    pub changed: bool,
    /// Things made from the rest of the document that were left as they were, for a person.
    pub stale: Vec<String>,
}

/// Which side something changed is taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// From one, which alone changed it, or as both have it.
    From(Side),
    Clash,
}

/// The three-way rule: what one side changed is taken from it, and what both changed is a clash
/// unless they agree.
pub fn choose<T: PartialEq + ?Sized>(base: &T, mine: &T, theirs: &T) -> Taken {
    if mine == theirs || mine == base {
        Taken::From(Side::Theirs)
    } else if theirs == base {
        Taken::From(Side::Mine)
    } else {
        Taken::Clash
    }
}

/// The document properties to set in `theirs`, `clash` settling what both changed: the title,
/// subject, description, keywords and who made it. Who saved last and when is each save's own.
pub fn merge_meta(
    base: &Meta,
    mine: &Meta,
    theirs: &Meta,
    clash: &mut dyn FnMut(Clash) -> Option<Side>,
) -> MetaChanges {
    let mut takes = |what: &str, of: &dyn Fn(&Meta) -> String| {
        let (b, m, t) = (of(base), of(mine), of(theirs));
        let side = match choose(&b, &m, &t) {
            Taken::From(side) => side,
            Taken::Clash => {
                let line = |s: &String| (!s.is_empty()).then(|| s.clone()).into_iter().collect();
                clash(Clash {
                    at: "document properties".to_owned(),
                    what: what.to_owned(),
                    mine: line(&m),
                    theirs: line(&t),
                })
                .unwrap_or(Side::Theirs)
            }
        };
        (side == Side::Mine).then_some(m)
    };
    MetaChanges {
        title: takes(tr_later!("title"), &|m| m.title.clone().unwrap_or_default()),
        subject: takes(tr_later!("subject"), &|m| {
            m.subject.clone().unwrap_or_default()
        }),
        description: takes(tr_later!("description"), &|m| {
            m.description.clone().unwrap_or_default()
        }),
        keywords: takes(tr_later!("keywords"), &|m| m.keywords.join(", "))
            .map(|_| mine.keywords.clone()),
        author: takes(tr_later!("author"), &|m| {
            m.initial_creator.clone().unwrap_or_default()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_change_is_taken_and_two_that_differ_clash() {
        assert_eq!(choose(&1, &1, &1), Taken::From(Side::Theirs));
        assert_eq!(choose(&1, &2, &1), Taken::From(Side::Mine));
        assert_eq!(choose(&1, &1, &2), Taken::From(Side::Theirs));
        assert_eq!(choose(&1, &2, &2), Taken::From(Side::Theirs));
        assert_eq!(choose(&1, &2, &3), Taken::Clash);
    }

    #[test]
    fn properties_merge_field_by_field() {
        let meta = |title: &str, subject: &str, creator: &str| Meta {
            title: Some(title.to_owned()),
            subject: Some(subject.to_owned()),
            creator: Some(creator.to_owned()),
            ..Meta::default()
        };
        let (base, mine) = (meta("a", "b", "x"), meta("mine", "c", "y"));
        let mut clashes = Vec::new();
        let changes = merge_meta(&base, &mine, &meta("theirs", "b", "z"), &mut |clash| {
            clashes.push(clash);
            None
        });
        assert_eq!(changes.subject.as_deref(), Some("c"));
        assert_eq!((changes.title, changes.author), (None, None));
        assert_eq!(clashes.len(), 1);
        assert_eq!(clashes[0].what, "title");
        assert_eq!(
            (&*clashes[0].mine[0], &*clashes[0].theirs[0]),
            ("mine", "theirs")
        );

        let settled = merge_meta(&base, &mine, &meta("theirs", "b", "z"), &mut |_| {
            Some(Side::Mine)
        });
        assert_eq!(settled.title.as_deref(), Some("mine"));
    }
}
