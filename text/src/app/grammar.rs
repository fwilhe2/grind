// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Grammar: the checker a shell attaches, and checking against it (`doc/grammar.md`).

use crate::{App, Arc, Caret, Range, Result, grammar};

impl App {
    /// Check grammar with `checker` from now on, or with `None` stop. Observers are not told, as
    /// for [`App::set_lexicon`]; the caller redraws.
    pub fn set_checker(&self, checker: Option<Arc<dyn grammar::Checker>>) {
        *self.checker.write().unwrap() = checker;
    }

    /// Every grammar finding in `blocks`, in document order. Each block is checked in the
    /// language the document states, or with none for the checker to guess.
    pub fn grammar(&self, blocks: Range<usize>) -> Vec<grammar::Flag> {
        let Some(checker) = self.checker.read().unwrap().clone() else {
            return Vec::new();
        };
        let language = self.language();
        let state = self.state.read().unwrap();
        let end = blocks.end.min(state.doc.blocks.len());
        let start = blocks.start.min(end);
        let blocks = state.doc.blocks[start..end]
            .iter()
            .enumerate()
            .map(|(i, block)| (start + i, block));
        let mut flags = grammar::check_blocks(blocks, language.as_deref(), checker.as_ref());
        flags.sort_by_key(|f| (f.block, f.finding.range.start, f.finding.range.end));
        flags
    }

    /// The grammar finding `at` is in or beside.
    pub fn grammar_at(&self, at: Caret) -> Option<grammar::Flag> {
        self.grammar(at.block..at.block + 1)
            .into_iter()
            .find(|f| f.finding.range.start <= at.offset && at.offset <= f.finding.range.end)
    }

    /// Replace what `flag` covers with `with`, as [`App::correct`] does, and answer the caret after
    /// it. Refused when that text has changed since the checker read it.
    pub fn correct_flag(&self, flag: &grammar::Flag, with: &str) -> Result<Caret> {
        let at = flag.caret();
        self.correct(at, &flag.covers, with)?;
        Ok(Caret {
            offset: at.offset + with.chars().count(),
            ..at
        })
    }

    /// Every grammar finding in the footnotes and endnotes cited in `blocks`, in document order.
    pub fn note_grammar(&self, blocks: Range<usize>) -> Vec<grammar::Flag> {
        let Some(checker) = self.checker.read().unwrap().clone() else {
            return Vec::new();
        };
        let language = self.language();
        let state = self.state.read().unwrap();
        let mut flags = grammar::check_notes(&state.doc, language.as_deref(), checker.as_ref());
        flags.retain(|flag| flag.mark.is_some_and(|mark| blocks.contains(&mark.block)));
        flags
    }
}
