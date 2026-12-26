// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the conversion carried, and what it did not — `grind_xlsx::report`'s twin: a converter
//! that lies about its losses is worse than one that refuses, and `--strict` turns any loss into a
//! non-zero exit.

use grind_core::{said, tr, tr_later};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

pub(crate) use grind_ooxml::Flavour;

/// A construct the conversion did not carry: something the output — the ODF this filter writes,
/// read by `grind_text` — does not express, never something this filter has not got to yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dropped {
    /// A comment whose text the document does not have — its id names nothing in
    /// `word/comments.xml` — or one the body never anchors, as a reply can be. Every other
    /// comment is carried, as an `office:annotation`.
    Comment,
    /// A tracked change around whole paragraphs or table rows. Changes within a paragraph are
    /// carried as ODF's own; these are applied — the inserted paragraph kept, the deleted one
    /// gone — and their history is not.
    TrackedChange,
    /// A text box (`w:txbxContent`): its text is kept, as paragraphs following the one that
    /// anchors it, and where it floated on the page is not.
    TextBox,
    /// A drawing that is not a picture: a shape, a chart, SmartArt, a canvas.
    Drawing,
    /// An equation (OMML, `m:oMath`).
    Equation,
    /// An embedded object (OLE), or an `altChunk` (a piece of HTML or RTF Word merges in).
    EmbeddedObject,
    /// A picture linked to a file or a URL rather than held in the document. **Never fetched.**
    LinkedPicture,
    /// A floating picture's position: it is kept, anchored to its paragraph, but not where on
    /// the page it floated. A picture the text runs through is carried where it floats.
    FloatingPosition,
    /// A picture's crop, for a picture whose own size is not known: it is shown whole.
    PictureCrop,
    /// A field other than a page number, a page count or a hyperlink — a date, a reference, a
    /// table of contents. Its last computed text is kept; it no longer updates.
    Field,
    /// A form field (a checkbox, a text input, a drop-down). Its text is kept.
    FormField,
    /// A content control (`w:sdt`) that is a control — a drop-down, a date picker, a checkbox,
    /// placeholder text. What it shows is kept as text; the control is not.
    ContentControl,
    /// A section set in more than one column.
    Columns,
    /// A paragraph positioned on the page (`w:framePr`). Its text is kept where it stands.
    Frame,
    /// A VBA project in a macro-enabled document. **Never executed.**
    Macro,
    /// A part of the package that would not unpack, or the rest of a document whose XML stops
    /// being well formed. What came before the damage is kept.
    Damaged,
    /// A tracked change of formatting (`w:rPrChange`, `w:pPrChange`): the new formatting is
    /// applied, and the record of the old is not.
    FormatChange,
    /// Line numbers in the margin (`w:lnNumType`), once per section.
    LineNumbering,
    /// A title, subject, description, keywords or category in `docProps/core.xml`.
    DocumentProperties,
}

impl Dropped {
    /// A plain-English name, for a report a person reads.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Dropped::Comment => tr_later!("comment"),
            Dropped::TrackedChange => tr_later!("tracked change (accepted)"),
            Dropped::TextBox => tr_later!("text box (its text kept in the flow)"),
            Dropped::Drawing => tr_later!("drawing"),
            Dropped::Equation => tr_later!("equation"),
            Dropped::EmbeddedObject => tr_later!("embedded object"),
            Dropped::LinkedPicture => tr_later!("linked picture"),
            Dropped::FloatingPosition => tr_later!("floating picture's position"),
            Dropped::PictureCrop => tr_later!("picture's crop"),
            Dropped::Field => tr_later!("field (kept as its text)"),
            Dropped::FormField => tr_later!("form field (kept as its text)"),
            Dropped::ContentControl => tr_later!("content control (kept as its text)"),
            Dropped::Columns => tr_later!("multi-column section"),
            Dropped::Frame => tr_later!("positioned paragraph"),
            Dropped::Macro => tr_later!("macro"),
            Dropped::Damaged => grind_ooxml::DAMAGED,
            Dropped::FormatChange => tr_later!("tracked formatting change (applied)"),
            Dropped::LineNumbering => tr_later!("line numbering"),
            Dropped::DocumentProperties => tr_later!("document properties"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Transitional or Strict — a fact about the file, stated rather than branched on.
    pub flavour: Flavour,
    pub paragraphs: usize,
    pub headings: usize,
    pub list_items: usize,
    pub tables: usize,
    pub images: usize,
    /// Footnotes and endnotes.
    pub notes: usize,
    /// Named paragraph and character styles carried.
    pub styles: usize,
    /// Comments carried, as `office:annotation`s.
    pub comments: usize,
    /// Tracked changes carried, as ODF's own tracked changes.
    pub changes: usize,
    pub dropped: BTreeMap<Dropped, usize>,
    /// Namespaces the file said a consumer must understand and this one does not
    /// (`mc:MustUnderstand`). Recorded, never a refusal.
    pub must_understand: BTreeSet<String>,
}

impl Report {
    pub fn drop_one(&mut self, what: Dropped) {
        self.drop_many(what, 1);
    }

    pub fn drop_many(&mut self, what: Dropped, count: usize) {
        if count > 0 {
            *self.dropped.entry(what).or_default() += count;
        }
    }

    /// Did the conversion lose anything at all? `--strict` is this question.
    #[must_use]
    pub fn lossless(&self) -> bool {
        self.dropped.is_empty()
    }

    /// Every loss, ranked by [`grind_ooxml::rank`].
    fn losses(&self) -> Vec<(usize, String)> {
        let mut losses: Vec<(usize, String)> = self
            .dropped
            .iter()
            .map(|(k, n)| (*n, said(k.label()).to_owned()))
            .collect();
        grind_ooxml::rank(&mut losses);
        losses
    }

    /// One sentence for a shell to keep up until it is dismissed, naming the largest losses —
    /// `None` when nothing was lost, and a shell then says nothing.
    #[must_use]
    pub fn warning(&self, name: &str) -> Option<String> {
        (!self.lossless()).then(|| grind_ooxml::warning(name, &self.losses()))
    }

    /// The whole report, one finding a line, for a shell's import report.
    #[must_use]
    pub fn log(&self, name: &str) -> String {
        let mut log = tr!(
            "{name}, imported from Word ({flavour})",
            name = name,
            flavour = self.flavour.label()
        );
        let _ = writeln!(
            log,
            "\n{}",
            tr!(
                "{paragraphs} paragraphs, {headings} headings, {items} list items, {tables} tables, {pictures} pictures, {notes} notes, {comments} comments, {changes} tracked changes, {styles} styles.",
                paragraphs = self.paragraphs,
                headings = self.headings,
                items = self.list_items,
                tables = self.tables,
                pictures = self.images,
                notes = self.notes,
                comments = self.comments,
                changes = self.changes,
                styles = self.styles
            )
        );
        if self.lossless() {
            let _ = writeln!(log, "\n{}", tr!("Nothing was lost."));
        } else {
            let _ = writeln!(log, "\n{}", tr!("Not carried:"));
            for (n, what) in self.losses() {
                let _ = writeln!(log, "  {what} ×{n}");
            }
        }
        if !self.must_understand.is_empty() {
            let _ = writeln!(
                log,
                "\n{}",
                tr!("Extensions the document asks for and grind does not read:")
            );
            for namespace in &self.must_understand {
                let _ = writeln!(log, "  {namespace}");
            }
        }
        log
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_warning_names_the_largest_losses_first() {
        let mut report = Report {
            paragraphs: 40,
            tables: 1,
            ..Report::default()
        };
        assert_eq!(report.warning("letter.docx"), None);
        assert!(report.log("letter.docx").contains("Nothing was lost."));
        report.drop_many(Dropped::Comment, 3);
        report.drop_one(Dropped::Equation);
        report.drop_many(Dropped::TrackedChange, 7);
        report.drop_one(Dropped::Macro);
        assert_eq!(
            report.warning("letter.docx").as_deref(),
            Some(
                "Not everything in letter.docx came across: tracked change (accepted) ×7, \
                 comment ×3, equation ×1 and 1 more kind."
            )
        );
        assert!(report.log("letter.docx").contains("  macro ×1\n"));
    }

    #[test]
    fn the_log_names_the_extensions_asked_for_and_only_when_there_are_some() {
        let mut report = Report::default();
        assert!(!report.log("a.docx").contains("Extensions"));
        report.must_understand.insert("urn:example:ext".to_owned());
        let log = report.log("a.docx");
        assert!(
            log.contains(
                "Extensions the document asks for and grind does not read:\n  urn:example:ext\n"
            ),
            "{log}"
        );
    }

    #[test]
    fn a_fresh_report_is_lossless_and_a_count_of_zero_is_no_loss() {
        let mut report = Report::default();
        assert!(report.lossless());
        report.drop_many(Dropped::Comment, 0);
        assert!(report.lossless());
    }
}
