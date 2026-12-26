// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the conversion carried, and what it did not — part of the output: a converter that lies
//! about its losses is worse than one that refuses. `--strict` turns any loss into a non-zero
//! exit.

use grind_core::{said, tr, tr_later};
use std::collections::{BTreeMap, BTreeSet};

use grind_sheet::model::Pos;

pub use crate::names::Flavour;

/// A construct the **model** has no home for — an enum, so a new kind of loss is a compile-time
/// decision. An entry names something a `grind_sheet::Document` cannot express, never something
/// this filter has not got to yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dropped {
    Chart,
    PivotTable,
    ConditionalFormat,
    /// A rule for what may be typed whose formula will not translate (`validations.rs`).
    DataValidation,
    /// A reply in a thread of comments, or a comment with no cell of its own (`comments.rs`).
    Comment,
    Drawing,
    Macro,
    ArrayFormula,
    StructuredReference,
    ExternalLink,
    SheetLocalName,
    MergedCells,
    RichText,
    /// A sheet whose data was imported and whose hidden-ness was not. The data is the last
    /// thing to throw away silently, so it is carried and the visibility is counted.
    HiddenSheet,
    ThemeColor,
    FontFamily,
    Protection,
    /// A form control that is not a checkbox — a button, a list, a spinner — or a checkbox with
    /// nowhere to go (`controls.rs`).
    FormControl,
    /// A link on a cell that holds no text, or one that goes nowhere (`links.rs`).
    Hyperlink,
    /// An Excel table (`<tablePart>`). Its cells are carried, and a structured reference into it
    /// is translated to the range it meant; the table's name, style and filter buttons are not.
    Table,
    /// How a sheet prints: landscape, a scale or fit to pages, a header or footer, a manual
    /// break, a print area or print titles. Once per sheet; default margins alone are not
    /// counted, since every workbook states them.
    PageSetup,
    /// A sparkline (`x14:sparkline`), counted per cell that drew one.
    Sparkline,
    /// A title, subject, description, keywords or category in `docProps/core.xml`.
    DocumentProperties,
    /// A part of the package that is missing or would not unpack, or a sheet, the strings or the comments
    /// whose XML stops being well formed. What came before the damage is kept.
    Damaged,
}

impl Dropped {
    /// A plain-English name, for a report a person reads.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Dropped::Chart => tr_later!("chart"),
            Dropped::PivotTable => tr_later!("pivot table"),
            Dropped::ConditionalFormat => tr_later!("conditional format"),
            Dropped::DataValidation => tr_later!("data validation"),
            Dropped::Comment => tr_later!("reply to a comment"),
            Dropped::Drawing => tr_later!("drawing"),
            Dropped::Macro => tr_later!("macro"),
            Dropped::ArrayFormula => tr_later!("array formula"),
            Dropped::StructuredReference => tr_later!("structured reference"),
            Dropped::ExternalLink => tr_later!("external link"),
            Dropped::SheetLocalName => tr_later!("sheet-local defined name"),
            Dropped::MergedCells => tr_later!("merged range"),
            Dropped::RichText => tr_later!("rich-text formatting within a cell"),
            Dropped::HiddenSheet => tr_later!("hidden sheet (the data was kept)"),
            Dropped::ThemeColor => tr_later!("theme colour"),
            Dropped::FontFamily => tr_later!("font family"),
            Dropped::Protection => tr_later!("protection"),
            Dropped::FormControl => tr_later!("form control"),
            Dropped::Hyperlink => tr_later!("hyperlink on a number, a formula or an empty cell"),
            Dropped::Table => tr_later!("table (its data kept)"),
            Dropped::PageSetup => tr_later!("page setup (per sheet)"),
            Dropped::Sparkline => tr_later!("sparkline"),
            Dropped::DocumentProperties => tr_later!("document properties"),
            Dropped::Damaged => grind_ooxml::DAMAGED,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Transitional or Strict — a fact about the file, stated rather than branched on.
    pub flavour: Flavour,
    pub sheets: usize,
    pub cells: usize,
    /// Bytes of text those cells hold, against `sheet::MAX_TEXT_BYTES`.
    pub text_bytes: usize,
    pub formulas: usize,
    /// Conditional-format rules carried as the model's one rule type (`rules.rs`). One that
    /// could not be is a `Dropped::ConditionalFormat`.
    pub rules: usize,
    /// Rules for what may be typed into a cell. One that could not be carried is a
    /// `Dropped::DataValidation`.
    pub validations: usize,
    /// Constructs the model has no home for, by kind and count.
    pub dropped: BTreeMap<Dropped, usize>,
    /// Functions a carried formula names that grind does not implement. The cached value is
    /// intact; recalculating would give `#NAME?`.
    pub unknown_functions: BTreeSet<String>,
    /// Cells whose formula could not be translated at all, by sheet index and why — the value
    /// was kept.
    pub untranslated: Vec<(usize, Pos, crate::formula::Refusal)>,
    /// The document's sheet names, by index, so [`Report::log`] can name a cell.
    pub sheet_names: Vec<String>,
    /// The same losses by **class**. [`Report::untranslated`] says where, this says why: "four
    /// structured references" is something a person can act on. Loop A′ prints it over
    /// LibreOffice's corpus.
    pub refused: BTreeMap<crate::formula::Refusal, usize>,
    /// Cells carrying a number format of their own.
    pub formatted: usize,
    /// Cells whose number format lost something, by class, once per cell. A class
    /// [`crate::numfmt::Unspellable::refuses`] cost the cell its whole format; any other only a
    /// piece.
    pub formats_lost: BTreeMap<crate::numfmt::Unspellable, usize>,
    /// Cells carrying a cell style of their own — a font, a fill, a border or an alignment
    /// that differs from the workbook's default.
    pub styled: usize,
    /// What the look lost, by class: per **cell** for a piece of a cell's style, per **track** for
    /// a zero-size row or column, once per **sheet** for panes, an outline or a sheet-wide width
    /// ([`crate::styles::Appearance`] says which). Apart from [`Report::dropped`], since a missing
    /// construct and a missing piece of formatting are different sentences.
    pub appearance_lost: BTreeMap<crate::styles::Appearance, usize>,
    /// Cells past `sheet::MAX_CELLS` or `sheet::MAX_TEXT_BYTES`, read and not carried. Not a [`Dropped`]: the model could
    /// hold them, the bound is this filter's — but a loss all the same, which [`Report::lossless`]
    /// reports.
    pub over_budget: usize,
    /// Namespaces the file said a consumer must understand and this one does not
    /// (`mc:MustUnderstand`). Recorded, never a refusal.
    pub must_understand: BTreeSet<String>,
    /// Defined names carried into `Document::names`.
    pub names: usize,
    /// Workbook-wide defined names whose expression could not be carried, with the class that
    /// stopped each — a union of two ranges, say, or a spelling ODF has no name for. The name
    /// is gone, and every formula that uses it recalculates to `#NAME?`.
    pub names_lost: Vec<(String, crate::formula::Refusal)>,
    /// Sheets whose name had to change, `(as the workbook spelled it, as the document does)`.
    /// Every reference to one was rewritten with it, so nothing *points* anywhere different;
    /// what is lost is the spelling, and a pipeline that finds sheets by name wants to know.
    pub renamed: Vec<(String, String)>,
}

impl Report {
    pub fn drop_one(&mut self, what: Dropped) {
        self.drop_many(what, 1);
    }

    /// Count one piece of the workbook's look that did not come through.
    pub fn lose(&mut self, what: crate::styles::Appearance) {
        *self.appearance_lost.entry(what).or_default() += 1;
    }

    pub fn drop_many(&mut self, what: Dropped, count: usize) {
        if count > 0 {
            *self.dropped.entry(what).or_default() += count;
        }
    }

    /// Every loss, as a person would name it, counted the way the report counts it and
    /// ranked by [`grind_ooxml::rank`].
    fn losses(&self) -> Vec<(usize, String)> {
        let mut losses: Vec<(usize, String)> = Vec::new();
        losses.extend(
            self.dropped
                .iter()
                .map(|(k, n)| (*n, said(k.label()).to_owned())),
        );
        losses.extend(
            self.appearance_lost
                .iter()
                .map(|(k, n)| (*n, said(k.label()).to_owned())),
        );
        losses.extend(
            self.formats_lost
                .iter()
                .map(|(k, n)| (*n, tr!("{what} (format)", what = said(k.label())))),
        );
        // A refusal that is also a `Dropped` kind (an array formula, a structured reference,
        // an external link) is already in the list above; the rest are counted here once.
        let formulas: usize = self
            .refused
            .iter()
            .filter(|(class, _)| class.dropped().is_none())
            .map(|(_, n)| n)
            .sum();
        if formulas > 0 {
            losses.push((formulas, tr!("formula kept as its value").to_owned()));
        }
        if !self.names_lost.is_empty() {
            losses.push((self.names_lost.len(), tr!("defined name").to_owned()));
        }
        if !self.renamed.is_empty() {
            losses.push((self.renamed.len(), tr!("sheet renamed").to_owned()));
        }
        if self.over_budget > 0 {
            losses.push((self.over_budget, tr!("cell past the size limit").to_owned()));
        }
        grind_ooxml::rank(&mut losses);
        losses
    }

    /// One sentence for a shell to keep up until it is dismissed, naming the largest losses —
    /// `None` when nothing was lost, and a shell then says nothing.
    #[must_use]
    pub fn warning(&self, name: &str) -> Option<String> {
        (!self.lossless()).then(|| grind_ooxml::warning(name, &self.losses()))
    }

    /// The whole report, one finding a line, for a shell's import report: what came across,
    /// then every loss, every cell whose formula became its value, every name and rename.
    #[must_use]
    pub fn log(&self, name: &str) -> String {
        use std::fmt::Write as _;
        let mut log = tr!(
            "{name}, imported from Excel ({flavour})",
            name = name,
            flavour = self.flavour.label()
        );
        let _ = writeln!(
            log,
            "\n{}",
            tr!(
                "{sheets} sheets, {cells} cells, {formulas} formulas, {names} defined names, {rules} conditional-format rules, {validations} data validations; {formatted} cells with a number format, {styled} with a style.",
                sheets = self.sheets,
                cells = self.cells,
                formulas = self.formulas,
                names = self.names,
                rules = self.rules,
                validations = self.validations,
                formatted = self.formatted,
                styled = self.styled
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
        if !self.untranslated.is_empty() {
            let _ = writeln!(log, "\n{}", tr!("Formulas kept as their saved values:"));
            for (sheet, at, why) in &self.untranslated {
                let cell =
                    grind_sheet::a1::format(self.sheet_names.get(*sheet).map(String::as_str), *at);
                let _ = writeln!(log, "  {cell}: {}", said(why.label()));
            }
        }
        if !self.names_lost.is_empty() {
            let _ = writeln!(log, "\n{}", tr!("Defined names not carried:"));
            for (lost, why) in &self.names_lost {
                let _ = writeln!(log, "  {lost}: {}", said(why.label()));
            }
        }
        if !self.renamed.is_empty() {
            let _ = writeln!(
                log,
                "\n{}",
                tr!("Sheets renamed, every reference following:")
            );
            for (from, to) in &self.renamed {
                let _ = writeln!(
                    log,
                    "  {}",
                    tr!("“{from}” is now “{to}”", from = from, to = to)
                );
            }
        }
        if !self.unknown_functions.is_empty() {
            let _ = writeln!(
                log,
                "\n{}",
                tr!(
                    "Functions grind does not calculate — the formulas came across and show their saved values:"
                )
            );
            let _ = writeln!(
                log,
                "  {}",
                self.unknown_functions
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        if !self.must_understand.is_empty() {
            let _ = writeln!(
                log,
                "\n{}",
                tr!("Extensions the workbook asks for and grind does not read:")
            );
            for namespace in &self.must_understand {
                let _ = writeln!(log, "  {namespace}");
            }
        }
        log
    }

    /// Did the conversion lose anything? `--strict` is this question. An untranslated formula
    /// counts — the value is right but no longer recalculates. An unknown function does not: the
    /// formula came through intact, and what grind can evaluate is not a fact about the
    /// conversion.
    #[must_use]
    pub fn lossless(&self) -> bool {
        self.dropped.is_empty()
            && self.untranslated.is_empty()
            && self.formats_lost.is_empty()
            && self.appearance_lost.is_empty()
            && self.names_lost.is_empty()
            && self.renamed.is_empty()
            && self.over_budget == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_warning_names_the_largest_losses_first() {
        let mut report = Report {
            sheets: 2,
            cells: 120,
            ..Report::default()
        };
        assert_eq!(report.warning("book.xlsx"), None);
        assert!(report.log("book.xlsx").contains("Nothing was lost."));
        report.drop_many(Dropped::MergedCells, 7);
        report.drop_one(Dropped::Chart);
        report.lose(crate::styles::Appearance::Underline);
        report.lose(crate::styles::Appearance::Underline);
        report.renamed.push(("A/B".into(), "A_B".into()));
        assert_eq!(
            report.warning("book.xlsx").as_deref(),
            Some(
                "Not everything in book.xlsx came across: merged range ×7, double underline \
                 (drawn single) ×2, chart ×1 and 1 more kind."
            )
        );
    }

    /// The log names every cell whose formula became its value, sheet and all.
    #[test]
    fn the_log_names_each_formula_kept_as_its_value() {
        let mut report = Report {
            sheet_names: vec!["Sales".into()],
            ..Report::default()
        };
        let why = crate::formula::Refusal::Syntax;
        report.untranslated.push((0, Pos::new(3, 1), why));
        let log = report.log("book.xlsx");
        assert!(
            log.contains(&format!("  Sales.B4: {}\n", said(why.label()))),
            "{log}"
        );
    }

    /// Each kind of loss the log has a section for appears when there is one, and only then.
    #[test]
    fn the_log_has_a_section_for_each_loss_there_is() {
        let sections = [
            "Defined names not carried:",
            "Sheets renamed",
            "Functions grind does not calculate",
            "Extensions the workbook asks for",
        ];
        let empty = Report::default().log("book.xlsx");
        for section in sections {
            assert!(!empty.contains(section), "{section}: {empty}");
        }
        let mut report = Report::default();
        let why = crate::formula::Refusal::Syntax;
        report.names_lost.push(("Total".into(), why));
        report.renamed.push(("A/B".into(), "A_B".into()));
        report.unknown_functions.insert("XLOOKUP".into());
        report.must_understand.insert("urn:example".into());
        let log = report.log("book.xlsx");
        for section in sections {
            assert!(log.contains(section), "{section}: {log}");
        }
        for line in [
            format!("  Total: {}\n", said(why.label())),
            "  “A/B” is now “A_B”\n".to_owned(),
            "  XLOOKUP\n".to_owned(),
            "  urn:example\n".to_owned(),
        ] {
            assert!(log.contains(&line), "{line}: {log}");
        }
    }

    #[test]
    fn formulas_kept_as_values_and_cells_past_the_limit_are_losses() {
        let mut report = Report::default();
        assert_eq!(report.losses(), []);
        report.refused.insert(crate::formula::Refusal::Syntax, 3);
        report.over_budget = 2;
        assert_eq!(
            report.losses(),
            [
                (3, "formula kept as its value".to_owned()),
                (2, "cell past the size limit".to_owned())
            ]
        );
    }

    #[test]
    fn a_fresh_report_is_lossless() {
        assert!(Report::default().lossless());
    }

    #[test]
    fn dropping_counts_by_kind() {
        let mut report = Report::default();
        report.drop_one(Dropped::Chart);
        report.drop_one(Dropped::Chart);
        report.drop_many(Dropped::MergedCells, 3);
        report.drop_many(Dropped::Comment, 0);
        assert_eq!(report.dropped[&Dropped::Chart], 2);
        assert_eq!(report.dropped[&Dropped::MergedCells], 3);
        assert!(!report.dropped.contains_key(&Dropped::Comment));
        assert!(!report.lossless());
    }

    /// A function grind has no implementation of is not a conversion loss, or `--strict` would
    /// fire on documents that converted perfectly.
    #[test]
    fn an_unknown_function_is_not_a_loss() {
        let mut report = Report::default();
        report.unknown_functions.insert("XLOOKUP".into());
        assert!(report.lossless());
    }
}
