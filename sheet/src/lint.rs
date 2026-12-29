// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The spreadsheet's lint rules (`doc/dsl.md` §4.3); [`grind_core::lint`] holds what a diagnostic
//! is (R8).
//!
//! Each rule asks the machinery that already answers its question: [`crate::graph::RefIndex`] for
//! what a formula reads (through `Engine::area`), and `recalculated` for whether a cached value is
//! still true, as [`crate::App::stale`] counts it. Addresses are `a1`'s, so each can be typed back
//! at `grind sheet get`.

pub use grind_core::lint::{Diagnostic, Options, Report, Rule, Severity};
/// The diagnostic vocabulary, `grind_core`'s, under this crate's path.
use grind_core::{tr, tr_n};

use grind_core::style::PALETTE;

use std::collections::{BTreeMap, BTreeSet};

use crate::a1;
use crate::formula::eval::{Address, Area, Engine};
use crate::formula::lex::{CellRef, Op};
use crate::formula::parse::{Expr, parse};
use crate::formula::shift::shift;
use crate::graph::RefIndex;
use crate::model::{CellValue, Document, Pos, Sheet};
use crate::spell::Lexicon;
use crate::style::CellStyle;
use crate::view::Names;

/// A cell whose cached value is not what its formula computes; ODF has no dirty bit, so every
/// reader shows the stale one until something recalculates. Only where this build can evaluate the
/// formula: one that would recalculate to an error is this engine's gap ([`crate::App::recalc`]'s
/// `spoiled`), not the document's.
pub(crate) const STALE_VALUE: Rule = Rule {
    id: "stale-value",
    severity: Severity::Warning,
    what: "a cell whose cached value disagrees with its formula",
};

/// A formula typing would refuse ([`crate::formula::check`]): one that does not parse, a cell
/// address without its brackets, Excel's spelling of a sheet or of a `COM.MICROSOFT.` function.
/// What a `.grind` or another program can still store. A warning: syntax outside what grind
/// reads (a quoted label) is this build's gap, but a slip is the document's, and either way the
/// cell recalculates to an error.
pub(crate) const UNREADABLE_FORMULA: Rule = Rule {
    id: "unreadable-formula",
    severity: Severity::Warning,
    what: "a formula that does not parse, or cannot mean what it says",
};

/// A formula naming a sheet the document does not have — what deleting a sheet leaves behind. An
/// error: it reads `#REF!` at the next recalculation.
pub(crate) const MISSING_SHEET: Rule = Rule {
    id: "missing-sheet",
    severity: Severity::Error,
    what: "a formula referencing a sheet that does not exist",
};

/// A formula reading a named single cell that holds nothing. Single-cell references only: an empty
/// cell inside a range is ordinary, and a reference finding one empty cell is the typo case — a
/// shifted column, a deleted row.
pub(crate) const EMPTY_REFERENCE: Rule = Rule {
    id: "empty-reference",
    severity: Severity::Warning,
    what: "a formula reading a cell that is empty",
};

/// A formula, or a typed number, where the cells either side of it in a line hold one formula
/// filled along it — the overwritten-formula mistake. A row or column whose neighbours break
/// their own lines there too is a subtotal or a section break, and left alone.
pub(crate) const INCONSISTENT_FORMULA: Rule = Rule {
    id: "inconsistent-formula",
    severity: Severity::Warning,
    what: "a cell breaking the formula filled either side of it",
};

/// `SUM`, `AVERAGE` and their kin over a line of numbers that stops one cell before its end or
/// starts one after its beginning, where that cell is a typed number with the same look as the
/// rest.
pub(crate) const SHORT_RANGE: Rule = Rule {
    id: "short-range",
    severity: Severity::Warning,
    what: "a range one cell short of the numbers it sums",
};

/// A number typed into a formula that a named single cell already holds — the name was meant,
/// and the two drift apart at the next change (`doc/view-modes.md` §4.2's magic constant, inside
/// formula text).
pub(crate) const HARD_CODED_INPUT: Rule = Rule {
    id: "hard-coded-input",
    severity: Severity::Warning,
    what: "a number in a formula that a named cell holds",
};

/// A text cell that is a number with its unit or currency beside it (`500 USD`, `€12`, `3 kg`)
/// among numbers in its column: arithmetic over the column skips it, since it is text.
pub(crate) const NUMBER_WITH_UNIT: Rule = Rule {
    id: "number-with-unit",
    severity: Severity::Warning,
    what: "a number written with its unit, as text, among numbers",
};

/// A number format whose own locale spells a number differently from the document's — `1.234,50`
/// in a document that writes `1,234.5` — so one column reads one way and the next the other.
pub(crate) const MIXED_LOCALE: Rule = Rule {
    id: "mixed-locale",
    severity: Severity::Warning,
    what: "a number format spelling numbers in a locale the document does not use",
};

/// A text cell that is plainly a number: in the other spelling (`1,5` in a document writing
/// `1.5`), or in the document's own among numbers. Arithmetic skips it, since it is text.
pub(crate) const NUMBER_AS_TEXT: Rule = Rule {
    id: "number-as-text",
    severity: Severity::Warning,
    what: "a number stored as text",
};

/// A text cell among numbers with one separator and three digits after it (`1.234`): a thousand
/// times more in one spelling than in the other, so only a person can say which was meant.
pub(crate) const AMBIGUOUS_NUMBER: Rule = Rule {
    id: "ambiguous-number",
    severity: Severity::Warning,
    what: "a number stored as text that reads a thousand times different in another locale",
};

/// A computed cell nothing reads, beside a formula that is not its fill — the calculation went
/// on without it. A hint, off unless asked for: a row of independent results is ordinary too.
pub(crate) const UNREAD_RESULT: Rule = Rule {
    id: "unread-result",
    severity: Severity::Hint,
    what: "a computed cell nothing reads, mid-calculation",
};

/// A colour that is not one of `grind_core::style::PALETTE`'s — a hint, off unless asked for,
/// since the palette is a default and never a limit.
pub const OFF_PALETTE: Rule = Rule {
    id: "off-palette",
    severity: Severity::Hint,
    what: "a colour outside the default palette",
};

/// Something the projection cannot spell — charts (`doc/projection-sheet.md`'s one gap) — so
/// converting to a `.grind` and back would lose exactly what this lists.
pub const UNSPELLABLE: Rule = Rule {
    id: "unspellable",
    severity: Severity::Warning,
    what: "a construct the projection cannot spell",
};

/// A word in a text cell the dictionary does not know (`doc/spelling.md`), under
/// `grind_text::lint::MISSPELT`'s id. Runs only with a dictionary attached ([`lint_with`]), so
/// turning spelling off silences it. Only typed text is checked. A warning, never a reason for
/// `grind lint` to fail.
pub const MISSPELT: Rule = Rule {
    id: "misspelt",
    severity: Severity::Warning,
    what: "a word the spelling dictionary does not know",
};

/// A filter keeping rows by something this build does not read ([`crate::Filter::unread`]): what
/// shows is not what the program that saved the file showed.
pub(crate) const UNAPPLIED_FILTER: Rule = Rule {
    id: "unapplied-filter",
    severity: Severity::Warning,
    what: "a filter condition that is not applied, so its rows all show",
};

/// Every rule this application has, in the order `grind sheet lint --rules` prints them.
pub const RULES: [Rule; 16] = [
    STALE_VALUE,
    UNREADABLE_FORMULA,
    MISSING_SHEET,
    EMPTY_REFERENCE,
    INCONSISTENT_FORMULA,
    SHORT_RANGE,
    HARD_CODED_INPUT,
    NUMBER_WITH_UNIT,
    MIXED_LOCALE,
    NUMBER_AS_TEXT,
    AMBIGUOUS_NUMBER,
    UNREAD_RESULT,
    OFF_PALETTE,
    UNSPELLABLE,
    MISSPELT,
    UNAPPLIED_FILTER,
];

/// Check a document against every rule `options` wants — all but [`MISSPELT`], which needs a
/// dictionary ([`lint_with`]).
#[must_use]
pub fn lint(doc: &Document, options: &Options) -> Report {
    lint_with(doc, options, None)
}

/// [`lint`], and spelling as well when there is a `lexicon` to check it against.
#[must_use]
pub fn lint_with(doc: &Document, options: &Options, lexicon: Option<&dyn Lexicon>) -> Report {
    let mut sink = Sink::new(doc, false);
    run(&mut sink, options, lexicon);
    let mut report = sink.report;
    report.sort();
    report
}

/// [`lint_with`], each finding with its line and column in the `.grind` file `doc` was read from.
pub(crate) fn located(doc: &Document, options: &Options, lexicon: Option<&dyn Lexicon>) -> Report {
    let mut report = lint_with(doc, options, lexicon);
    if let Some(source) = doc.projection_source.as_deref() {
        report.locate_in(source);
    }
    report
}

/// Every cell a finding covers, each with the findings on it — what the grid marks
/// ([`crate::view::Overlays::findings`]). A finding about many cells (a column of numbers stored
/// as text) marks every one of them; spelling has its own underline and is left out.
#[must_use]
pub fn marks(doc: &Document, options: &Options) -> Marks {
    let mut sink = Sink::new(doc, true);
    run(&mut sink, options, None);
    Marks(sink.marks)
}

fn run(out: &mut Sink<'_>, options: &Options, lexicon: Option<&dyn Lexicon>) {
    let doc = out.doc;
    if options.wants(&STALE_VALUE) {
        stale_values(doc, out);
    }
    if options.wants(&UNREADABLE_FORMULA) {
        unreadable_formulas(doc, out);
    }
    if options.wants(&MISSING_SHEET) {
        missing_sheets(doc, out);
    }
    if options.wants(&EMPTY_REFERENCE) {
        empty_references(doc, out);
    }
    if options.wants(&INCONSISTENT_FORMULA) {
        inconsistent_formulas(doc, out);
    }
    if options.wants(&SHORT_RANGE) {
        short_ranges(doc, out);
    }
    if options.wants(&HARD_CODED_INPUT) {
        hard_coded_inputs(doc, out);
    }
    if options.wants(&NUMBER_WITH_UNIT) {
        numbers_with_units(doc, out);
    }
    if options.wants(&MIXED_LOCALE) {
        mixed_locales(doc, out);
    }
    if options.wants(&NUMBER_AS_TEXT) || options.wants(&AMBIGUOUS_NUMBER) {
        numbers_as_text(doc, options, out);
    }
    if options.wants(&UNREAD_RESULT) {
        unread_results(doc, out);
    }
    if options.wants(&OFF_PALETTE) {
        off_palette(doc, out);
    }
    if options.wants(&UNAPPLIED_FILTER) {
        unapplied_filters(doc, out);
    }
    if options.wants(&UNSPELLABLE) {
        unspellable(doc, out);
    }
    if let Some(lexicon) = lexicon
        && options.wants(&MISSPELT)
    {
        misspelt(doc, lexicon, out);
    }
}

/// One finding as a marked cell carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub rule: &'static str,
    pub severity: Severity,
    /// The finding's message; a group's names its first cell and how many more.
    pub message: String,
}

/// [`marks`]' answer.
#[derive(Clone, Debug, Default)]
pub struct Marks(BTreeMap<Address, Vec<Finding>>);

impl Marks {
    /// The findings on one cell, worst first.
    #[must_use]
    pub fn at(&self, address: Address) -> &[Finding] {
        self.0.get(&address).map_or(&[], Vec::as_slice)
    }

    /// Every marked cell in a rectangle of one sheet, in reading order: one lookup per row, so a
    /// sheet with a column of findings costs a screenful, not the column.
    pub fn within(
        &self,
        sheet: usize,
        rows: std::ops::Range<u32>,
        cols: std::ops::Range<u32>,
    ) -> impl Iterator<Item = (Pos, &[Finding])> {
        let rows = if cols.is_empty() { 0..0 } else { rows };
        rows.flat_map(move |row| {
            let first = Address::new(sheet, Pos::new(row, cols.start));
            let last = Address::new(sheet, Pos::new(row, cols.end - 1));
            self.0
                .range(first..=last)
                .map(|(a, found)| (a.pos, found.as_slice()))
        })
    }
}

/// What the rules report into: the report, and, when marking, the cells each finding covers.
struct Sink<'d> {
    doc: &'d Document,
    report: Report,
    marking: bool,
    marks: BTreeMap<Address, Vec<Finding>>,
}

impl<'d> Sink<'d> {
    fn new(doc: &'d Document, marking: bool) -> Self {
        Sink {
            doc,
            report: Report::default(),
            marking,
            marks: BTreeMap::new(),
        }
    }

    /// One finding about one cell. `false` once the report is full: stop looking.
    fn push(&mut self, rule: &Rule, address: Address, message: String) -> bool {
        self.push_over(rule, address, &[], message)
    }

    /// One finding at `first` that is about `more` cells as well.
    fn push_over(
        &mut self,
        rule: &Rule,
        first: Address,
        more: &[Address],
        message: String,
    ) -> bool {
        let finding = self.marking.then(|| Finding {
            rule: rule.id,
            severity: rule.severity,
            message: message.clone(),
        });
        if !self
            .report
            .push(Diagnostic::new(rule, at(self.doc, first), message))
        {
            return false;
        }
        if let Some(finding) = finding {
            for address in std::iter::once(&first).chain(more) {
                let found = self.marks.entry(*address).or_default();
                if !found.contains(&finding) {
                    found.push(finding.clone());
                    found.sort_by_key(|f| f.severity);
                }
            }
        }
        true
    }

    /// A finding about no one cell.
    fn report(&mut self, diagnostic: Diagnostic) -> bool {
        self.report.push(diagnostic)
    }
}

/// `Sheet1.B12` — a cell as a person types it, which is what every rule here reports against.
fn at(doc: &Document, address: Address) -> String {
    let name = doc.sheets.get(address.sheet).map(|s| s.name.as_str());
    a1::format(name, address.pos)
}

fn stale_values(doc: &Document, out: &mut Sink<'_>) {
    for (sheet, pos, computed) in crate::stale_cells(doc) {
        let previous = doc.sheets[sheet].get(pos);
        // No cached value is not a wrong one: a hand-written document (`cell B5
        // "=SUM([.B2:.B4])"`) has none until `grind sheet recalc`.
        if previous.is_empty() {
            continue;
        }
        if !out.push(
            &STALE_VALUE,
            Address::new(sheet, pos),
            tr!(
                "holds {value} and its formula computes {result}",
                value = shown(&previous),
                result = shown(&computed)
            ),
        ) {
            return;
        }
    }
}

fn numbers_with_units(doc: &Document, out: &mut Sink<'_>) {
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for (pos, text) in sheet.text_cells() {
            let Some((number, unit)) = number_and_unit(&text, doc.locale.as_ref()) else {
                continue;
            };
            if numbers_around(sheet, pos) < 2 {
                continue;
            }
            if !out.push(
                &NUMBER_WITH_UNIT,
                Address::new(index, pos),
                tr!("holds \"{text}\" as text, so arithmetic over the column skips it; write {number} and put {unit} in the heading or the number format", text = text, number = number, unit = unit),
            ) {
                return;
            }
        }
    }
}

/// One diagnostic per column, at its heading.
fn unapplied_filters(doc: &Document, out: &mut Sink<'_>) {
    for (index, sheet) in doc.sheets.iter().enumerate() {
        let Some(filter) = sheet.filter() else {
            continue;
        };
        for field in &filter.unread {
            let heading = Pos::new(filter.start.row, filter.column(*field));
            let said = tr!(
                "the file filters this column by something grind does not read, such as a colour or part of a text, so rows it hides may show"
            );
            if !out.push(
                &UNAPPLIED_FILTER,
                Address::new(index, heading),
                said.to_owned(),
            ) {
                return;
            }
        }
    }
}

/// One diagnostic per sheet and foreign locale, at its first cell, counting the cells it shows.
fn mixed_locales(doc: &Document, out: &mut Sink<'_>) {
    let ours = grind_core::locale::sample(doc.locale.as_ref());
    for (index, sheet) in doc.sheets.iter().enumerate() {
        let mut found: BTreeMap<String, (Vec<Address>, String)> = BTreeMap::new();
        for (pos, format) in sheet.formats() {
            if sheet.get(pos).is_empty() {
                continue;
            }
            let Some(shown) = crate::locale_fix::foreign(format, doc) else {
                continue;
            };
            let tag = format
                .locale
                .as_ref()
                .map_or_else(String::new, grind_core::locale::Locale::tag);
            found
                .entry(tag)
                .or_insert((Vec::new(), shown))
                .0
                .push(Address::new(index, pos));
        }
        for (tag, (cells, shown)) in found {
            let (first, more) = cells.split_first().expect("one cell per entry");
            if !out.push_over(
                &MIXED_LOCALE,
                *first,
                more,
                tr_n!(
                    "this cell formats numbers in {tag} ({shown}) where the document writes {ours}; `grind sheet normalize-locale` makes it follow the document",
                    "{count} cells from here format numbers in {tag} ({shown}) where the document writes {ours}; `grind sheet normalize-locale` makes them follow the document",
                    cells.len(),
                    tag = tag,
                    shown = shown,
                    ours = ours
                ),
            ) {
                return;
            }
        }
    }
}

/// One `number-as-text` finding per sheet and spelling, at its first cell, naming how many more
/// and where, since a table of numbers that arrived as text is one mistake; each
/// `ambiguous-number` cell alone, since each wants its own answer.
fn numbers_as_text(doc: &Document, options: &Options, out: &mut Sink<'_>) {
    use crate::locale_fix::Spelled;
    let locale = doc.locale.as_ref();
    for (index, sheet) in doc.sheets.iter().enumerate() {
        let (mut other_way, mut own_way) = (Vec::new(), Vec::new());
        for found in misplaced(sheet, locale) {
            match found.spelled {
                Spelled::Ambiguous(other) if options.wants(&AMBIGUOUS_NUMBER) => {
                    let text = &found.text;
                    if !out.push(
                        &AMBIGUOUS_NUMBER,
                        Address::new(index, found.pos),
                        tr!("holds \"{text}\" as text: {here} in this document's spelling, {other} in the other, which this column also uses; type the one meant", text = text, here = crate::numfmt::spell_number(found.value, locale), other = crate::numfmt::spell_number(other, locale)),
                    ) {
                        return;
                    }
                }
                Spelled::Ambiguous(_) => {}
                Spelled::Other => other_way.push(found),
                Spelled::Own => own_way.push(found),
            }
        }
        if !options.wants(&NUMBER_AS_TEXT) {
            continue;
        }
        for group in [other_way, own_way] {
            let Some((first, others)) = group.split_first() else {
                continue;
            };
            let text = &first.text;
            let more = match others.len() {
                0 => String::new(),
                n => {
                    let rows = || group.iter().map(|found| found.pos.row);
                    let cols = || group.iter().map(|found| found.pos.col);
                    let corner = |row: Option<u32>, col: Option<u32>| {
                        a1::format(None, Pos::new(row.unwrap_or(0), col.unwrap_or(0)))
                    };
                    tr_n!(
                        ", as does {count} more cell in {start}:{end}",
                        ", as do {count} more cells in {start}:{end}",
                        n,
                        start = corner(rows().min(), cols().min()),
                        end = corner(rows().max(), cols().max())
                    )
                }
            };
            let message = if first.spelled == Spelled::Other {
                tr!(
                    "holds \"{text}\" as text, a number spelled in another locale{more}; this document writes it {number}",
                    text = text,
                    more = more,
                    number = crate::numfmt::spell_number(first.value, locale)
                )
            } else {
                tr!(
                    "holds \"{text}\" as text among numbers{more}; arithmetic skips them",
                    text = text,
                    more = more
                )
            };
            let more: Vec<_> = others.iter().map(|c| Address::new(index, c.pos)).collect();
            if !out.push_over(
                &NUMBER_AS_TEXT,
                Address::new(index, first.pos),
                &more,
                message,
            ) {
                return;
            }
        }
    }
}

/// A text cell that should be a number, as [`misplaced`] finds it.
pub(crate) struct Misplaced {
    pub pos: Pos,
    pub text: String,
    pub value: f64,
    pub spelled: crate::locale_fix::Spelled,
}

/// The text cells of `sheet` that should be numbers: in the other spelling wherever they stand, and
/// in the document's own only among numbers — a column of which some arrived as text still counts
/// as one. One separator and three digits (`1,200`) is ambiguous only in a column that also spells
/// numbers the other way; elsewhere it reads the document's way. Never a cell formatted as text.
/// What `number-as-text` and `ambiguous-number` report and `App::normalize_locale` converts.
pub(crate) fn misplaced(
    sheet: &Sheet,
    locale: Option<&grind_core::locale::Locale>,
) -> Vec<Misplaced> {
    use crate::locale_fix::{Spelled, text_number};
    let numeric = |value: &CellValue| match value {
        CellValue::Number(_) => true,
        CellValue::Text(t) => text_number(t, locale).is_some(),
        _ => false,
    };
    let candidates: Vec<Misplaced> = sheet
        .text_cells()
        .into_iter()
        .filter(|(pos, _)| {
            sheet
                .format(*pos)
                .is_none_or(|f| f.kind != crate::numfmt::Kind::Text)
        })
        .filter_map(|(pos, text)| {
            let (value, spelled) = text_number(&text, locale)?;
            Some(Misplaced {
                pos,
                text,
                value,
                spelled,
            })
        })
        .collect();
    let mixed: BTreeSet<u32> = candidates
        .iter()
        .filter(|c| c.spelled == Spelled::Other)
        .map(|c| c.pos.col)
        .collect();
    candidates
        .into_iter()
        .map(|mut c| {
            if matches!(c.spelled, Spelled::Ambiguous(_)) && !mixed.contains(&c.pos.col) {
                c.spelled = Spelled::Own;
            }
            c
        })
        .filter(|c| c.spelled == Spelled::Other || around(sheet, c.pos, numeric) >= 2)
        .collect()
}

/// `text` split into a number the typing rule reads and the unit or currency beside it: letters
/// after it (`500 USD`, `3kg`), or a currency sign either side (`€12`, `12 €`).
fn number_and_unit<'t>(
    text: &'t str,
    locale: Option<&grind_core::locale::Locale>,
) -> Option<(&'t str, &'t str)> {
    const CURRENCY: &[char] = &['$', '€', '£', '¥', '₹', '₽', '₩', '₺', '₪'];
    let text = text.trim();
    let unit = |s: &str| {
        // `2nd` is a rank, not a quantity.
        let ordinal = ["st", "nd", "rd", "th"].contains(&s);
        let letters = !s.is_empty()
            && !ordinal
            && s.chars().count() <= 6
            && s.chars().all(char::is_alphabetic);
        letters || (s.chars().count() == 1 && s.starts_with(CURRENCY))
    };
    let number = |s: &str| crate::reading::read(s, locale, false).is_some();
    if let Some(sign) = text.chars().next().filter(|c| CURRENCY.contains(c)) {
        let (head, rest) = text.split_at(sign.len_utf8());
        let rest = rest.trim_start();
        return number(rest).then_some((rest, head));
    }
    let split = text.find(|c: char| c.is_alphabetic() || CURRENCY.contains(&c))?;
    let (head, tail) = text.split_at(split);
    let head = head.trim_end();
    (unit(tail) && number(head)).then_some((head, tail))
}

/// How many of the two nearest filled cells above `pos` and the two below hold numbers.
fn numbers_around(sheet: &Sheet, pos: Pos) -> usize {
    around(sheet, pos, |value| matches!(value, CellValue::Number(_)))
}

/// How many of the two nearest filled cells above `pos` and the two below are `numeric`.
fn around(sheet: &Sheet, pos: Pos, numeric: impl Fn(&CellValue) -> bool) -> usize {
    const LOOK: u32 = 50;
    let nearest = |rows: &mut dyn Iterator<Item = u32>| {
        rows.map(|row| sheet.get(Pos::new(row, pos.col)))
            .filter(|value| !value.is_empty())
            .take(2)
            .filter(|value| numeric(value))
            .count()
    };
    let above = pos.row.saturating_sub(LOOK)..pos.row;
    let below = pos.row + 1..pos.row.saturating_add(LOOK);
    nearest(&mut above.rev()) + nearest(&mut below.into_iter())
}

/// A cell value as a diagnostic spells it — quoted when text, so an empty cell and an empty string
/// differ.
fn shown(value: &crate::CellValue) -> String {
    use crate::CellValue::{Bool, Empty, Number, Text};
    match value {
        Empty => "nothing".to_owned(),
        Number(n) => crate::formula::value::format_number(*n),
        Text(s) => format!("{s:?}"),
        Bool(b) => b.to_string(),
    }
}

fn unreadable_formulas(doc: &Document, out: &mut Sink<'_>) {
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for (pos, formula) in sheet.formulas() {
            let message = match parse(formula) {
                Err(e) => tr!(
                    "{formula} does not parse: {why}",
                    formula = formula,
                    why = e
                ),
                Ok(_) => match crate::formula::check(formula.trim_prefix("of:"), |name| {
                    doc.name(name).is_some()
                }) {
                    Err(e) => format!("{formula}: {e}"),
                    Ok(()) => continue,
                },
            };
            if !out.push(&UNREADABLE_FORMULA, Address::new(index, pos), message) {
                return;
            }
        }
    }
}

fn missing_sheets(doc: &Document, out: &mut Sink<'_>) {
    for (index, sheet) in doc.sheets.iter().enumerate() {
        // A rule's condition is a formula too, reported at its base cell
        // (`doc/conditional-format.md`).
        let conditions = sheet
            .rules()
            .iter()
            .map(|rule| (rule.base, rule.condition.as_str()));
        let accepted = (sheet.validations().iter())
            .flat_map(|rule| rule.accepts.formulas().map(|formula| (rule.base, formula)));
        for (pos, formula) in sheet.formulas().chain(conditions).chain(accepted) {
            let Ok(expr) = parse(formula) else {
                // A formula that will not parse reads nothing nameable, as in
                // `graph::RefIndex::build`.
                continue;
            };
            let mut named = Vec::new();
            sheet_names(&expr, &mut named);
            for name in named {
                if doc
                    .sheets
                    .iter()
                    .any(|s| s.name.eq_ignore_ascii_case(&name))
                {
                    continue;
                }
                if !out.push(
                    &MISSING_SHEET,
                    Address::new(index, pos),
                    tr!(
                        "names the sheet \"{name}\", which this document does not have",
                        name = name
                    ),
                ) {
                    return;
                }
            }
        }
    }
}

/// Every sheet name a formula's references mention, deduplicated in order — read off the syntax,
/// since `Engine::area`'s `None` has several causes and the diagnostic must name the sheet.
/// Existence is checked case-insensitively (§5.11).
fn sheet_names(expr: &Expr, out: &mut Vec<String>) {
    let mut take = |cell: &CellRef| {
        if let Some(name) = &cell.sheet
            && !out.iter().any(|seen| seen.eq_ignore_ascii_case(name))
        {
            out.push(name.clone());
        }
    };
    match expr {
        Expr::Ref(reference) => {
            // An external document is not open, so nothing in it can be checked either (§5.8).
            if reference.source.is_some() {
                return;
            }
            take(&reference.start);
            if let Some(end) = &reference.end {
                take(end);
            }
        }
        Expr::Call { args, .. } => args.iter().for_each(|arg| sheet_names(arg, out)),
        Expr::Array(rows) => rows.iter().flatten().for_each(|arg| sheet_names(arg, out)),
        Expr::Prefix(_, inner) | Expr::Postfix(_, inner) | Expr::Paren(inner) => {
            sheet_names(inner, out);
        }
        Expr::Binary(_, left, right) => {
            sheet_names(left, out);
            sheet_names(right, out);
        }
        Expr::Number(_) | Expr::Text(_) | Expr::Error(_) | Expr::Name(_) | Expr::Empty => {}
    }
}

fn empty_references(doc: &Document, out: &mut Sink<'_>) {
    let index = RefIndex::build(doc);
    for from in index.formula_cells().collect::<Vec<_>>() {
        for area in index.reads(from) {
            if area.rows.len() != 1 || area.cols.len() != 1 {
                continue;
            }
            let pos = Pos::new(area.rows.start, area.cols.start);
            let Some(sheet) = doc.sheets.get(area.sheet) else {
                continue;
            };
            // A formula cell is not empty before it is computed.
            if !sheet.get(pos).is_empty() || sheet.formula(pos).is_some() {
                continue;
            }
            if !out.push(
                &EMPTY_REFERENCE,
                from,
                tr!(
                    "reads {cell}, which is empty",
                    cell = at(doc, Address::new(area.sheet, pos))
                ),
            ) {
                return;
            }
        }
    }
}

/// What a cell holds, as far as a line of cells is concerned. A formula is one whatever its cached
/// value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Empty,
    Formula,
    Number,
    Other,
}

fn kind(sheet: &Sheet, pos: Pos) -> Kind {
    if sheet.formula(pos).is_some() {
        return Kind::Formula;
    }
    match sheet.get(pos) {
        CellValue::Empty => Kind::Empty,
        CellValue::Number(_) => Kind::Number,
        _ => Kind::Other,
    }
}

/// `pos` moved `steps` cells along `(rows, cols)`, when that is still on the sheet.
fn step(pos: Pos, (rows, cols): (u32, u32), steps: u32) -> Option<Pos> {
    Some(Pos::new(
        pos.row.checked_add(rows * steps)?,
        pos.col.checked_add(cols * steps)?,
    ))
}

/// Every formula on a sheet that parses, by position.
fn parsed(sheet: &Sheet) -> BTreeMap<Pos, Expr> {
    sheet
        .formulas()
        .filter_map(|(pos, formula)| Some((pos, parse(formula).ok()?)))
        .collect()
}

/// The two directions a formula is filled in: down a column and along a row.
const LINES: [(u32, u32); 2] = [(1, 0), (0, 1)];

fn inconsistent_formulas(doc: &Document, out: &mut Sink<'_>) {
    for (index, sheet) in doc.sheets.iter().enumerate() {
        let formulas = parsed(sheet);
        let mut reported = BTreeSet::new();
        for &first in formulas.keys() {
            for line in LINES {
                let Some((middle, last, expected)) = breach(sheet, &formulas, first, line) else {
                    continue;
                };
                // The same break one line over, on either side, is a column or row that is
                // meant to differ — a percentage between two totals.
                if reported.contains(&middle)
                    || !ordinary(sheet, [first, middle, last], line)
                    || beside(first, line)
                        .into_iter()
                        .flatten()
                        .any(|other| breach(sheet, &formulas, other, line).is_some())
                {
                    continue;
                }
                let holds = match &formulas.get(&middle) {
                    Some(found) => tr!("computes ={formula}", formula = found),
                    None => match sheet.get(middle) {
                        CellValue::Number(n) => tr!(
                            "holds the number {number}",
                            number = crate::formula::value::format_number(n)
                        ),
                        _ => continue,
                    },
                };
                reported.insert(middle);
                let address = |pos| at(doc, Address::new(index, pos));
                if !out.push(
                    &INCONSISTENT_FORMULA,
                    Address::new(index, middle),
                    tr!(
                        "{holds} where {first} and {last} either side fill ={formula}; here that would be ={expected}",
                        holds = holds,
                        first = address(first),
                        last = address(last),
                        formula = formulas[&first],
                        expected = expected
                    ),
                ) {
                    return;
                }
            }
        }
    }
}

/// Where the formula at `first`, filled two cells along `line`, is the formula there and the cell
/// in between holds something else — another formula or a typed number. Returns the middle, the
/// far end and the formula the middle would hold. A formula with nothing that moves when filled
/// (`=-3`) is no fill.
fn breach(
    sheet: &Sheet,
    formulas: &BTreeMap<Pos, Expr>,
    first: Pos,
    line: (u32, u32),
) -> Option<(Pos, Pos, Expr)> {
    let expr = formulas.get(&first)?;
    let (middle, last) = (step(first, line, 1)?, step(first, line, 2)?);
    let (rows, cols) = (i64::from(line.0), i64::from(line.1));
    let expected = shift(expr, rows, cols);
    if expected == *expr || formulas.get(&last)? != &shift(expr, 2 * rows, 2 * cols) {
        return None;
    }
    let differs = match (formulas.get(&middle), sheet.formula(middle)) {
        // Two formulas taking turns along the line is a pattern, not a break in one.
        (Some(found), _) => {
            let behind = Pos::new(
                first.row.wrapping_sub(line.0),
                first.col.wrapping_sub(line.1),
            );
            *found != expected
                && step(first, line, 3)
                    .and_then(|beyond| formulas.get(&beyond))
                    .is_none_or(|beyond| *beyond != shift(found, 2 * rows, 2 * cols))
                && formulas
                    .get(&behind)
                    .is_none_or(|behind| shift(behind, 2 * rows, 2 * cols) != *found)
        }
        // One that does not parse is `#NAME?` already, and says so itself.
        (None, Some(_)) => false,
        (None, None) => kind(sheet, middle) == Kind::Number,
    };
    differs.then_some((middle, last, expected))
}

/// The cells before and after `pos` across `line`.
fn beside(pos: Pos, (rows, cols): (u32, u32)) -> [Option<Pos>; 2] {
    let before = pos.row.checked_sub(cols).zip(pos.col.checked_sub(rows));
    let after = pos.row.checked_add(cols).zip(pos.col.checked_add(rows));
    [before, after].map(|at| at.map(|(row, col)| Pos::new(row, col)))
}

/// Whether the cells beside `middle`, across the line, are the kind their own neighbours along
/// the line are — false for a subtotal row, whose label and blanks break every column at once.
fn ordinary(sheet: &Sheet, cells: [Pos; 3], line: (u32, u32)) -> bool {
    let [first, middle, last] = cells.map(|pos| beside(pos, line));
    (0..2).all(|side| {
        let (Some(a), Some(m), Some(b)) = (first[side], middle[side], last[side]) else {
            return true;
        };
        let (a, m, b) = (kind(sheet, a), kind(sheet, m), kind(sheet, b));
        a != b || m == a
    })
}

/// The functions a range of numbers is summarised by, where leaving a number out changes the
/// answer.
const AGGREGATES: [&str; 8] = [
    "SUM", "AVERAGE", "COUNT", "COUNTA", "MIN", "MAX", "PRODUCT", "MEDIAN",
];

fn short_ranges(doc: &Document, out: &mut Sink<'_>) {
    let engine = Engine::new(doc);
    let mut found = Vec::new();
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for (pos, expr) in parsed(sheet) {
            let from = Address::new(index, pos);
            let mut ranges = Vec::new();
            aggregated(&expr, &mut ranges);
            for reference in ranges {
                let Some(area) = engine.area(reference, from) else {
                    continue;
                };
                let Some(target) = doc.sheets.get(area.sheet) else {
                    continue;
                };
                for (outside, before) in one_short(target, &area) {
                    found.push((
                        from,
                        area.clone(),
                        Address::new(area.sheet, outside),
                        before,
                    ));
                }
            }
        }
    }
    // A cell several formulas all leave out — running totals from one row on — is a boundary
    // somebody chose.
    let mut left_out: BTreeMap<Address, BTreeSet<Address>> = BTreeMap::new();
    for (from, _, outside, _) in &found {
        left_out.entry(*outside).or_default().insert(*from);
    }
    for (from, area, outside, before) in found {
        if left_out[&outside].len() > 1 {
            continue;
        }
        let range = format!(
            "{}:{}",
            at(
                doc,
                Address::new(area.sheet, Pos::new(area.rows.start, area.cols.start))
            ),
            a1::format(None, Pos::new(area.rows.end - 1, area.cols.end - 1)),
        );
        if !out.push(
            &SHORT_RANGE,
            from,
            if before {
                tr!(
                    "reads {range} and leaves out {cell}, the number just before it",
                    range = range,
                    cell = at(doc, outside)
                )
            } else {
                tr!(
                    "reads {range} and leaves out {cell}, the number just after it",
                    range = range,
                    cell = at(doc, outside)
                )
            },
        ) {
            return;
        }
    }
}

/// Every reference an [`AGGREGATES`] call takes as an argument.
fn aggregated<'e>(expr: &'e Expr, out: &mut Vec<&'e crate::formula::lex::Reference>) {
    match expr {
        Expr::Call { name, args } => {
            let summarises = AGGREGATES.iter().any(|f| f.eq_ignore_ascii_case(name));
            for arg in args {
                let mut arg = arg;
                while let Expr::Paren(inner) = arg {
                    arg = inner;
                }
                match arg {
                    Expr::Ref(reference) if summarises => out.push(reference),
                    _ => aggregated(arg, out),
                }
            }
        }
        Expr::Prefix(_, inner) | Expr::Postfix(_, inner) | Expr::Paren(inner) => {
            aggregated(inner, out);
        }
        Expr::Binary(_, left, right) => {
            aggregated(left, out);
            aggregated(right, out);
        }
        Expr::Number(_)
        | Expr::Text(_)
        | Expr::Error(_)
        | Expr::Ref(_)
        | Expr::Name(_)
        | Expr::Empty
        | Expr::Array(_) => {}
    }
}

/// The cell just before or after a one-wide `area` that should have been in it: a typed number
/// with the look of the area's end cell, beside which the line of numbers stops.
/// `true` is before.
fn one_short(sheet: &Sheet, area: &Area) -> Vec<(Pos, bool)> {
    let (along, cell): (std::ops::Range<u32>, Box<dyn Fn(u32) -> Pos>) =
        match (area.rows.len(), area.cols.len()) {
            (2.., 1) => {
                let col = area.cols.start;
                (area.rows.clone(), Box::new(move |row| Pos::new(row, col)))
            }
            (1, 2..) => {
                let row = area.rows.start;
                (area.cols.clone(), Box::new(move |col| Pos::new(row, col)))
            }
            _ => return Vec::new(),
        };
    let typed = |i: u32| kind(sheet, cell(i)) == Kind::Number;
    let alike = |a: u32, b: u32| {
        typed(a)
            && typed(b)
            && sheet.style(cell(a)) == sheet.style(cell(b))
            && sheet.format(cell(a)) == sheet.format(cell(b))
    };
    let mut found = Vec::new();
    if along.start > 0
        && alike(along.start - 1, along.start)
        && (along.start == 1 || !typed(along.start - 2))
    {
        found.push((cell(along.start - 1), true));
    }
    if alike(along.end, along.end - 1) && !typed(along.end + 1) {
        found.push((cell(along.end), false));
    }
    found
}

/// A whole number in a formula is as often a count, a day or an argument as an input — `12` is
/// months and a degree of freedom alike — so only a fraction is taken for a rate or a price.
fn trivial(n: f64) -> bool {
    n.fract() == 0.0
}

fn hard_coded_inputs(doc: &Document, out: &mut Sink<'_>) {
    let names = Names::build(doc);
    let inputs: Vec<(f64, &str, Address)> = names
        .anchors()
        .iter()
        .filter(|anchor| !anchor.is_range())
        .filter_map(|anchor| {
            let pos = Pos::new(anchor.rows.start, anchor.cols.start);
            let sheet = doc.sheets.get(anchor.sheet)?;
            match (kind(sheet, pos), sheet.get(pos)) {
                (Kind::Number, CellValue::Number(n)) if !trivial(n) => {
                    Some((n, anchor.name.as_str(), Address::new(anchor.sheet, pos)))
                }
                _ => None,
            }
        })
        .collect();
    if inputs.is_empty() {
        return;
    }
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for (pos, expr) in parsed(sheet) {
            let mut literals = Vec::new();
            numbers(&expr, &mut literals);
            literals.dedup();
            for n in literals {
                let Some((_, name, input)) = inputs.iter().find(|(value, ..)| *value == n) else {
                    continue;
                };
                if !out.push(
                    &HARD_CODED_INPUT,
                    Address::new(index, pos),
                    tr!(
                        "writes {number} where the name {name} ({cell}) holds it",
                        number = crate::formula::value::format_number(n),
                        name = name,
                        cell = at(doc, *input)
                    ),
                ) {
                    return;
                }
            }
        }
    }
}

/// The number `expr` is, with a leading `-` and a trailing `%` applied: `-19%` is the literal
/// somebody wrote.
fn literal(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Number(n) => Some(*n),
        Expr::Prefix(Op::Sub, inner) => Some(-literal(inner)?),
        Expr::Postfix(Op::Percent, inner) => Some(literal(inner)? / 100.0),
        _ => None,
    }
}

/// Every number typed into a formula.
fn numbers(expr: &Expr, out: &mut Vec<f64>) {
    if let Some(n) = literal(expr) {
        out.push(n);
        return;
    }
    match expr {
        Expr::Prefix(_, inner) | Expr::Postfix(_, inner) | Expr::Paren(inner) => {
            numbers(inner, out);
        }
        Expr::Binary(_, left, right) => {
            numbers(left, out);
            numbers(right, out);
        }
        Expr::Call { args, .. } => args.iter().for_each(|arg| numbers(arg, out)),
        Expr::Array(rows) => rows.iter().flatten().for_each(|arg| numbers(arg, out)),
        Expr::Number(_)
        | Expr::Text(_)
        | Expr::Error(_)
        | Expr::Ref(_)
        | Expr::Name(_)
        | Expr::Empty => {}
    }
}

fn unread_results(doc: &Document, out: &mut Sink<'_>) {
    let index = RefIndex::build(doc);
    // Past the cap a cell that is read can look unread.
    if index.truncated() {
        return;
    }
    let names = Names::build(doc);
    for (number, sheet) in doc.sheets.iter().enumerate() {
        // ponytail: a chart names its ranges as text this rule does not resolve, so a sheet with
        // one is skipped rather than told its plotted results are unread.
        if !sheet.charts().is_empty() {
            continue;
        }
        let formulas = parsed(sheet);
        for (&pos, expr) in &formulas {
            let here = Address::new(number, pos);
            if index.is_referenced(here) || names.anchors().iter().any(|a| a.contains(here)) {
                continue;
            }
            let reads = index.reads(here);
            if reads.is_empty() {
                continue;
            }
            // Beside it, not its fill, and reading everything it reads: the same inputs, taken
            // further without it.
            let next = LINES.into_iter().find_map(|line| {
                let next = step(pos, line, 1)?;
                let moved = shift(expr, i64::from(line.0), i64::from(line.1));
                let further = index.reads(Address::new(number, next));
                (formulas.get(&next)? != &moved
                    && reads.iter().all(|a| further.iter().any(|b| contains(b, a))))
                .then_some(next)
            });
            let Some(next) = next else { continue };
            if !out.push(
                &UNREAD_RESULT,
                here,
                tr!("nothing reads it, though {cell} beside it reads the same cells and computes on", cell = at(doc, Address::new(number, next))),
            ) {
                return;
            }
        }
    }
}

fn contains(outer: &Area, inner: &Area) -> bool {
    outer.sheet == inner.sheet
        && outer.rows.start <= inner.rows.start
        && inner.rows.end <= outer.rows.end
        && outer.cols.start <= inner.cols.start
        && inner.cols.end <= outer.cols.end
}

fn off_palette(doc: &Document, out: &mut Sink<'_>) {
    for (index, sheet) in doc.sheets.iter().enumerate() {
        let ruled = sheet.rules().iter().map(|rule| (rule.base, &rule.style));
        for (pos, style) in sheet.styles().chain(ruled) {
            for colour in colours(style) {
                if !out.push(
                    &OFF_PALETTE,
                    Address::new(index, pos),
                    tr!(
                        "{colour} is not one of the palette's colours",
                        colour = colour
                    ),
                ) {
                    return;
                }
            }
        }
    }
}

/// The colours a cell style sets that the palette lacks — text and background, not borders, whose
/// colour is part of a line. `transparent` is no background.
fn colours(style: &CellStyle) -> Vec<&str> {
    [style.color.as_deref(), style.background.as_deref()]
        .into_iter()
        .flatten()
        .filter(|colour| *colour != "transparent")
        .filter(|colour| {
            !PALETTE
                .iter()
                .any(|(_, hex)| hex.eq_ignore_ascii_case(colour))
        })
        .collect()
}

fn unspellable(doc: &Document, out: &mut Sink<'_>) {
    for sheet in &doc.sheets {
        for (index, chart) in sheet.charts().iter().enumerate() {
            if !out.report(Diagnostic::new(
                &UNSPELLABLE,
                // A chart is anchored to a point, not a cell, so the address is the sheet and the
                // position is in the message.
                sheet.name.clone(),
                format!(
                    "chart {} ({}) at {},{} has no projection node, so a .grind of this document would not carry it",
                    index + 1,
                    chart.kind.class(),
                    chart.x,
                    chart.y
                ),
            )) {
                return;
            }
        }
    }
}

fn misspelt(doc: &Document, lexicon: &dyn Lexicon, out: &mut Sink<'_>) {
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for wrong in crate::spell::check_sheet(index, sheet, None, lexicon) {
            if !out.report(Diagnostic::new(
                &MISSPELT,
                wrong.address(&sheet.name),
                tr!(
                    "\"{word}\" is not in the {language} dictionary",
                    word = wrong.word,
                    language = lexicon.language()
                ),
            )) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CellValue, Sheet};

    /// A document of one sheet, from `(address, value-or-formula)` pairs: a leading `=` is a
    /// formula with no cached value, anything else is a literal.
    fn doc(cells: &[(&str, &str)]) -> Document {
        sheets(&[("Sheet1", cells)])
    }

    fn sheets(spec: &[(&str, &[(&str, &str)])]) -> Document {
        let mut doc = Document::default();
        doc.sheets.clear();
        for (name, cells) in spec {
            let mut sheet = Sheet::new(*name);
            for (address, text) in *cells {
                let reference = a1::parse(address).expect("an address");
                let start = &reference.start;
                let pos = Pos::new(
                    start.row.expect("a row").index,
                    start.col.expect("a column").index,
                );
                match text.strip_prefix('=') {
                    Some(_) => sheet.set_formula(pos, (*text).to_owned()),
                    None => sheet.set(
                        pos,
                        match text.parse::<f64>() {
                            Ok(n) => CellValue::Number(n),
                            Err(_) => CellValue::Text((*text).to_owned()),
                        },
                    ),
                }
            }
            doc.sheets.push(sheet);
        }
        doc
    }

    fn ids(report: &Report) -> Vec<&str> {
        report.diagnostics.iter().map(|d| d.rule).collect()
    }

    fn quiet() -> Options {
        Options::default()
    }

    #[test]
    fn a_cached_value_that_disagrees_with_its_formula_is_reported() {
        let mut doc = doc(&[("A1", "2"), ("A2", "3")]);
        doc.sheets[0].set_formula(Pos::new(2, 0), "=[.A1]+[.A2]".to_owned());
        doc.sheets[0].set(Pos::new(2, 0), CellValue::Number(99.0));

        let report = lint(&doc, &quiet());
        assert_eq!(ids(&report), ["stale-value"]);
        assert_eq!(report.diagnostics[0].at, "Sheet1.A3");
        assert!(
            report.diagnostics[0].message.contains("99")
                && report.diagnostics[0].message.contains('5'),
            "{}",
            report.diagnostics[0].message
        );

        // Correct the cache and the document is quiet.
        doc.sheets[0].set(Pos::new(2, 0), CellValue::Number(5.0));
        assert!(lint(&doc, &quiet()).is_empty());
    }

    #[test]
    fn a_function_this_build_does_not_have_is_not_the_documents_fault() {
        // `BESSELJ` is outside the Small Group: recalculating would give `#NAME?`, the engine's
        // gap, counted as `spoiled`.
        let mut doc = doc(&[]);
        doc.sheets[0].set_formula(Pos::new(0, 0), "=BESSELJ(1;1)".to_owned());
        doc.sheets[0].set(Pos::new(0, 0), CellValue::Number(0.44).clone());
        assert!(lint(&doc, &quiet()).is_empty());
    }

    #[test]
    fn a_formula_typing_would_refuse_says_what_to_write() {
        let mut doc = doc(&[]);
        doc.sheets[0].set_formula(Pos::new(2, 0), "=SUM(A1:A2)".to_owned());
        let report = lint(&doc, &quiet());
        assert_eq!(ids(&report), ["unreadable-formula"]);
        assert!(report.diagnostics[0].message.ends_with("write [.A1:.A2]"));
    }

    #[test]
    fn a_formula_that_does_not_parse_says_why() {
        let mut doc = doc(&[]);
        doc.sheets[0].set_formula(Pos::new(1, 0), "=SUM([.A1:A2])".to_owned());
        let report = lint(&doc, &quiet());
        assert_eq!(ids(&report), ["unreadable-formula"]);
        assert_eq!(report.diagnostics[0].at, "Sheet1.A2");
        assert!(
            report.diagnostics[0]
                .message
                .contains("second end of a range")
        );
    }

    #[test]
    fn a_formula_naming_a_sheet_that_is_gone_says_which_one() {
        let mut doc = sheets(&[("Data", &[("A1", "1")]), ("Report", &[])]);
        doc.sheets[1].set_formula(Pos::new(0, 0), "=[Gone.A1]+[Data.A1]".to_owned());
        let report = lint(&doc, &quiet());
        assert_eq!(ids(&report), ["missing-sheet"]);
        assert_eq!(report.diagnostics[0].at, "Report.A1");
        assert!(report.diagnostics[0].message.contains("Gone"));

        // Case is no difference (§5.11).
        doc.sheets[1].set_formula(Pos::new(0, 0), "=[dATA.A1]".to_owned());
        assert!(lint(&doc, &quiet()).is_empty());
    }

    #[test]
    fn reading_one_empty_cell_is_reported_and_an_empty_cell_in_a_range_is_not() {
        let mut doc = doc(&[("B2", "1"), ("B3", "2")]);
        // B4 is empty and inside the range; C1 is empty and named on its own.
        doc.sheets[0].set_formula(Pos::new(5, 0), "=SUM([.B2:.B4])+[.C1]".to_owned());
        let report = lint(&doc, &quiet());
        assert_eq!(ids(&report), ["empty-reference"]);
        assert!(report.diagnostics[0].message.contains("Sheet1.C1"));
    }

    #[test]
    fn a_cell_holding_a_formula_and_no_answer_yet_is_not_empty() {
        // A hand-written projection has formulas and no cached values; none of those references is
        // empty.
        let mut doc = doc(&[("A1", "2")]);
        doc.sheets[0].set_formula(Pos::new(1, 0), "=[.A1]*2".to_owned());
        doc.sheets[0].set_formula(Pos::new(2, 0), "=[.A2]*2".to_owned());
        let report = lint(&doc, &quiet());
        assert!(
            !ids(&report).contains(&"empty-reference"),
            "{:?}",
            report.diagnostics
        );
    }

    #[test]
    fn an_off_palette_colour_is_a_hint_and_silent_by_default() {
        let mut doc = doc(&[("A1", "1")]);
        doc.sheets[0].set_style(
            Pos::new(0, 0),
            CellStyle {
                color: Some("#123456".to_owned()),
                background: Some("#ff4136".to_owned()),
                ..CellStyle::default()
            },
        );
        assert!(lint(&doc, &quiet()).is_empty());
        let report = lint(
            &doc,
            &Options {
                hints: true,
                off: Vec::new(),
            },
        );
        assert_eq!(ids(&report), ["off-palette"], "only the one not in it");
        assert!(report.diagnostics[0].message.contains("#123456"));
    }

    /// Quantities in B, prices in C and `=[.Bn]*[.Cn]` in D, for rows 2 to `last`.
    fn order_lines(last: u32) -> Vec<(String, String)> {
        let mut cells = vec![
            ("B1".to_owned(), "Qty".to_owned()),
            ("C1".to_owned(), "Price".to_owned()),
        ];
        for row in 2..=last {
            cells.push((format!("B{row}"), format!("{row}")));
            cells.push((format!("C{row}"), "2.5".to_owned()));
            cells.push((format!("D{row}"), format!("=[.B{row}]*[.C{row}]")));
        }
        cells
    }

    fn doc_of(cells: &[(String, String)]) -> Document {
        let borrowed: Vec<(&str, &str)> = cells
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        doc(&borrowed)
    }

    fn set(doc: &mut Document, address: &str, text: &str) {
        let reference = a1::parse(address).expect("an address");
        let pos = Pos::new(
            reference.start.row.expect("a row").index,
            reference.start.col.expect("a column").index,
        );
        if text.strip_prefix('=').is_some() {
            doc.sheets[0].set_formula(pos, text.to_owned());
        } else {
            doc.sheets[0].clear_formula(pos);
            doc.sheets[0].set(pos, CellValue::Number(text.parse().expect("a number")));
        }
    }

    fn found(doc: &Document, rule: &Rule) -> Vec<(String, String)> {
        lint(
            doc,
            &Options {
                hints: true,
                off: Vec::new(),
            },
        )
        .diagnostics
        .into_iter()
        .filter(|d| d.rule == rule.id)
        .map(|d| (d.at, d.message))
        .collect()
    }

    #[test]
    fn a_formula_filled_down_a_column_is_consistent() {
        assert!(
            found(&doc_of(&order_lines(8)), &INCONSISTENT_FORMULA).is_empty(),
            "{:?}",
            found(&doc_of(&order_lines(8)), &INCONSISTENT_FORMULA)
        );
    }

    #[test]
    fn a_number_typed_over_a_filled_formula_is_reported_with_the_formula_it_replaced() {
        let mut doc = doc_of(&order_lines(8));
        set(&mut doc, "D5", "12.5");
        let found = found(&doc, &INCONSISTENT_FORMULA);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "Sheet1.D5");
        assert!(found[0].1.contains("12.5"), "{}", found[0].1);
        assert!(found[0].1.contains("=[.B5]*[.C5]"), "{}", found[0].1);
    }

    #[test]
    fn a_formula_that_breaks_its_fill_is_reported() {
        let mut doc = doc_of(&order_lines(8));
        set(&mut doc, "D5", "=[.B5]*[.C4]");
        let found = found(&doc, &INCONSISTENT_FORMULA);
        assert_eq!(
            found.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(),
            ["Sheet1.D5"]
        );
    }

    #[test]
    fn a_subtotal_row_breaks_every_column_and_is_left_alone() {
        let mut doc = doc_of(&order_lines(8));
        // Row 5 is a subtotal: its quantity and price are gone and D sums what is above.
        doc.sheets[0].set(Pos::new(4, 1), CellValue::Text("Subtotal".to_owned()));
        doc.sheets[0].set(Pos::new(4, 2), CellValue::Empty);
        set(&mut doc, "D5", "=SUM([.D2:.D4])");
        assert!(
            found(&doc, &INCONSISTENT_FORMULA).is_empty(),
            "{:?}",
            found(&doc, &INCONSISTENT_FORMULA)
        );
    }

    #[test]
    fn a_column_meant_to_differ_on_every_row_is_left_alone() {
        // D and F are totals and E a share between them, on every row: E breaks the row's fill
        // each time, which makes it a column of its own.
        let mut doc = doc(&[]);
        for row in 1..=5 {
            set(&mut doc, &format!("B{row}"), "2");
            set(&mut doc, &format!("C{row}"), "3");
            set(
                &mut doc,
                &format!("D{row}"),
                &format!("=[.B{row}]+[.C{row}]"),
            );
            set(&mut doc, &format!("E{row}"), &format!("=[.D{row}]/[.D$9]"));
            set(
                &mut doc,
                &format!("F{row}"),
                &format!("=[.C{row}]+[.D{row}]"),
            );
        }
        assert!(
            found(&doc, &INCONSISTENT_FORMULA).is_empty(),
            "{:?}",
            found(&doc, &INCONSISTENT_FORMULA)
        );
    }

    #[test]
    fn two_formulas_taking_turns_along_a_row_are_a_pattern() {
        let mut doc = doc(&[]);
        for col in ["B", "D", "F"] {
            set(&mut doc, &format!("{col}2"), &format!("=[.{col}1]*2"));
        }
        for col in ["C", "E", "G"] {
            set(&mut doc, &format!("{col}2"), &format!("=SUM([.{col}1])"));
        }
        assert!(
            found(&doc, &INCONSISTENT_FORMULA).is_empty(),
            "{:?}",
            found(&doc, &INCONSISTENT_FORMULA)
        );
    }

    #[test]
    fn a_sum_that_stops_one_row_short_is_reported() {
        let mut doc = doc_of(&order_lines(8));
        set(&mut doc, "B10", "=SUM([.B2:.B7])");
        let found = found(&doc, &SHORT_RANGE);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "Sheet1.B10");
        assert!(found[0].1.contains("Sheet1.B8"), "{}", found[0].1);

        // The whole line is quiet; so is a sum that starts at the header.
        set(&mut doc, "B10", "=SUM([.B2:.B8])");
        set(&mut doc, "C10", "=SUM([.C1:.C8])");
        assert!(
            super::tests::found(&doc, &SHORT_RANGE).is_empty(),
            "{:?}",
            super::tests::found(&doc, &SHORT_RANGE)
        );
    }

    #[test]
    fn a_sum_that_starts_one_row_late_is_reported() {
        let mut doc = doc_of(&order_lines(8));
        set(&mut doc, "B10", "=SUM([.B3:.B8])");
        let found = found(&doc, &SHORT_RANGE);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].1.contains("Sheet1.B2"), "{}", found[0].1);
    }

    #[test]
    fn a_number_with_another_look_is_not_part_of_the_line() {
        // A year above the column is a heading, and is set apart by its style.
        let mut doc = doc_of(&order_lines(8));
        set(&mut doc, "B1", "2026");
        doc.sheets[0].set_style(
            Pos::new(0, 1),
            CellStyle {
                font_weight: Some("bold".to_owned()),
                ..CellStyle::default()
            },
        );
        set(&mut doc, "B10", "=SUM([.B2:.B8])");
        assert!(
            found(&doc, &SHORT_RANGE).is_empty(),
            "{:?}",
            found(&doc, &SHORT_RANGE)
        );
    }

    #[test]
    fn a_literal_a_named_cell_holds_is_reported_and_arithmetic_is_not() {
        let mut doc = doc(&[("A1", "0.19"), ("B1", "100")]);
        doc.names
            .insert("tax_rate".to_owned(), "[$Sheet1.$A$1]".to_owned());
        set(&mut doc, "B2", "=[.B1]*19%");
        set(&mut doc, "B3", "=[.B1]*(1+[.A1])/2");
        let found = found(&doc, &HARD_CODED_INPUT);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "Sheet1.B2");
        assert!(found[0].1.contains("tax_rate"), "{}", found[0].1);
    }

    #[test]
    fn a_result_the_next_formula_ignores_is_a_hint() {
        let mut doc = doc(&[("A1", "4"), ("B1", "2.5")]);
        set(&mut doc, "C1", "=[.A1]*[.B1]");
        set(&mut doc, "D1", "=[.A1]*[.B1]*1.19");
        let found = found(&doc, &UNREAD_RESULT);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "Sheet1.C1");
        assert!(lint(&doc, &quiet()).is_empty(), "a hint, off by default");

        // Reading it is the fix; a fill beside it is not a calculation going on.
        set(&mut doc, "D1", "=[.C1]*1.19");
        assert!(
            super::tests::found(&doc, &UNREAD_RESULT).is_empty(),
            "{:?}",
            super::tests::found(&doc, &UNREAD_RESULT)
        );
        assert!(
            super::tests::found(&doc_of(&order_lines(8)), &UNREAD_RESULT).is_empty(),
            "{:?}",
            super::tests::found(&doc_of(&order_lines(8)), &UNREAD_RESULT)
        );
    }

    #[test]
    fn every_rule_has_a_unique_id_and_a_description() {
        for (i, rule) in RULES.iter().enumerate() {
            assert!(!rule.what.is_empty(), "{} says what it checks", rule.id);
            assert!(
                RULES[..i].iter().all(|other| other.id != rule.id),
                "{} appears twice",
                rule.id
            );
        }
    }

    fn pos(address: &str) -> Pos {
        let reference = a1::parse(address).expect("an address");
        let start = &reference.start;
        Pos::new(
            start.row.expect("a row").index,
            start.col.expect("a column").index,
        )
    }

    fn put(doc: &mut Document, address: &str, value: CellValue) {
        doc.sheets[0].set(pos(address), value);
    }

    fn text(s: &str) -> CellValue {
        CellValue::Text(s.to_owned())
    }

    /// `1,5` in a document writing `1.5` is a number spelled elsewhere, wherever it stands; text in
    /// the document's own spelling is one only among numbers, and an identifier or a year never.
    #[test]
    fn a_number_stored_as_text() {
        let mut doc = doc(&[("A1", "Amount"), ("A2", "100"), ("A3", "250"), ("A6", "75")]);
        put(&mut doc, "A4", text("12.5"));
        put(&mut doc, "A5", text("007"));
        put(&mut doc, "A7", text("2024"));
        put(&mut doc, "C1", text("Note"));
        put(&mut doc, "C2", text("1,5"));
        put(&mut doc, "D2", text("12.5"));
        let found = found(&doc, &NUMBER_AS_TEXT);
        let cells: Vec<&str> = found.iter().map(|(at, _)| at.as_str()).collect();
        assert_eq!(cells, ["Sheet1.A4", "Sheet1.C2"], "{found:?}");
        assert!(found[1].1.contains("writes it 1.5"), "{}", found[1].1);

        // Formatted as text, it was made text on purpose.
        doc.sheets[0].set_format(
            pos("A4"),
            crate::numfmt::preset(crate::numfmt::Kind::Text, 0, false, ""),
        );
        assert_eq!(found_at(&doc, &NUMBER_AS_TEXT), ["Sheet1.C2"]);
    }

    /// `1.234` is a thousand times different in the other spelling, which matters only in a column
    /// that uses the other spelling too: there it is its own rule, both readings named.
    #[test]
    fn a_number_stored_as_text_that_reads_two_ways() {
        let mut doc = doc(&[("A1", "100"), ("A2", "250"), ("A4", "75")]);
        doc.locale = grind_core::locale::Locale::parse("de-DE");
        put(&mut doc, "A3", text("1.234"));
        assert_eq!(found_at(&doc, &AMBIGUOUS_NUMBER), Vec::<String>::new());
        let alone = found(&doc, &NUMBER_AS_TEXT);
        assert_eq!(alone.len(), 1, "{alone:?}");
        assert!(alone[0].1.contains("among numbers"), "{alone:?}");

        put(&mut doc, "A5", text("2.5"));
        let found = found(&doc, &AMBIGUOUS_NUMBER);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0]
                .1
                .contains("1234 in this document's spelling, 1,234 in the other"),
            "{}",
            found[0].1
        );
        assert_eq!(found_at(&doc, &NUMBER_AS_TEXT), ["Sheet1.A5"]);
    }

    /// A table of numbers stored as text is one finding, counting the cells and naming where.
    #[test]
    fn a_column_of_numbers_stored_as_text_is_one_finding() {
        let mut doc = doc(&[("A1", "Rate")]);
        for row in 2..=40 {
            put(&mut doc, &format!("A{row}"), text(&format!("{row}.5")));
        }
        let found = found(&doc, &NUMBER_AS_TEXT);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "Sheet1.A2");
        assert!(
            found[0].1.contains("as do 38 more cells in A2:A40"),
            "{}",
            found[0].1
        );
    }

    /// A format whose locale spells numbers otherwise is reported once per sheet and locale; one
    /// whose locale spells them alike, or that shows no separator, is not.
    #[test]
    fn a_format_in_another_locale() {
        use crate::numfmt::{Kind, preset};
        let mut doc = doc(&[
            ("B2", "1234.5"),
            ("B3", "99"),
            ("C2", "1"),
            ("D2", "2"),
            ("E2", "3"),
        ]);
        let locale = |tag| grind_core::locale::Locale::parse(tag);
        let german = preset(Kind::Number, 2, true, "").in_locale(locale("de-DE"));
        let sheet = &mut doc.sheets[0];
        sheet.set_format(pos("B2"), german.clone());
        sheet.set_format(pos("B3"), german.clone());
        // Formatted and empty: nothing shows.
        sheet.set_format(pos("B4"), german);
        sheet.set_format(
            pos("C2"),
            preset(Kind::Number, 2, true, "").in_locale(locale("en-GB")),
        );
        sheet.set_format(
            pos("D2"),
            preset(Kind::Date, 0, false, "").in_locale(locale("de-DE")),
        );
        sheet.set_format(
            pos("E2"),
            preset(Kind::Number, 0, false, "").in_locale(locale("fr-FR")),
        );
        let found = found(&doc, &MIXED_LOCALE);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "Sheet1.B2");
        assert!(
            found[0]
                .1
                .starts_with("2 cells from here format numbers in de-DE (1.234,57)")
        );
    }

    /// A finding about a group marks every cell in it, and one about a single cell marks that one;
    /// a cell with two findings carries both.
    #[test]
    fn marks_cover_every_cell_a_finding_is_about() {
        use crate::numfmt::{Kind, preset};
        let mut doc = doc(&[("A1", "Rate"), ("B2", "1234.5"), ("B3", "99")]);
        for row in 2..=6 {
            put(&mut doc, &format!("A{row}"), text(&format!("{row}.5")));
        }
        let german =
            preset(Kind::Number, 2, true, "").in_locale(grind_core::locale::Locale::parse("de-DE"));
        doc.sheets[0].set_format(pos("B2"), german.clone());
        doc.sheets[0].set_format(pos("B3"), german);
        let marks = marks(&doc, &Options::default());
        let rules = |address: &str| -> Vec<&str> {
            marks
                .at(Address::new(0, pos(address)))
                .iter()
                .map(|f| f.rule)
                .collect()
        };
        for row in 2..=6 {
            assert_eq!(rules(&format!("A{row}")), ["number-as-text"], "A{row}");
        }
        assert_eq!(rules("B2"), ["mixed-locale"]);
        assert_eq!(rules("B3"), ["mixed-locale"]);
        assert_eq!(rules("A1"), Vec::<&str>::new());
        let within: Vec<Pos> = marks.within(0, 2..4, 0..1).map(|(p, _)| p).collect();
        assert_eq!(within, [pos("A3"), pos("A4")]);
    }

    fn found_at(doc: &Document, rule: &Rule) -> Vec<String> {
        found(doc, rule).into_iter().map(|(at, _)| at).collect()
    }

    #[test]
    fn a_filter_condition_not_read_is_found_at_its_heading() {
        let mut doc = doc(&[("B2", "Who"), ("C2", "Amount"), ("C3", "5")]);
        let mut filter = crate::Filter::new("f", pos("B2"), pos("C3"));
        filter.when.extend(
            crate::filter::Condition::read("> 1", None, doc.null_date).map(|when| (0, when)),
        );
        doc.sheets[0].set_filter(Some(filter.clone()));
        assert_eq!(found_at(&doc, &UNAPPLIED_FILTER), [""; 0]);
        filter.unread.insert(1);
        doc.sheets[0].set_filter(Some(filter));
        assert_eq!(found_at(&doc, &UNAPPLIED_FILTER), ["Sheet1.C2"]);
    }

    /// `500 USD` among numbers is flagged; a heading, a rank, a code and text among text are not.
    #[test]
    fn a_number_written_with_its_unit_among_numbers() {
        let doc = doc(&[
            ("A1", "Price"),
            ("A2", "100"),
            ("A3", "250"),
            ("A4", "500 USD"),
            ("A5", "€12"),
            ("A6", "75"),
            ("A7", "2nd"),
            ("A8", "Q1"),
            ("B1", "Weight"),
            ("B2", "3 kg"),
            ("B3", "light"),
        ]);
        let found = found(&doc, &NUMBER_WITH_UNIT);
        let cells: Vec<&str> = found.iter().map(|(at, _)| at.as_str()).collect();
        assert_eq!(cells, ["Sheet1.A4", "Sheet1.A5"]);
        assert!(
            found[0].1.contains("write 500 and put USD"),
            "{}",
            found[0].1
        );
    }

    /// Typed, `2 days` is a number; `3 kg` beside it is still text and still flagged.
    #[test]
    fn a_typed_duration_is_no_number_with_a_unit() {
        let app = crate::App::new();
        for (row, text) in ["4", "2 days", "6", "3 kg", "5"].iter().enumerate() {
            app.enter(0, Pos::new(row as u32, 0), text, crate::RecalcMode::No)
                .unwrap();
        }
        let found = found(&app.state.read().unwrap().doc, &NUMBER_WITH_UNIT);
        let cells: Vec<&str> = found.iter().map(|(at, _)| at.as_str()).collect();
        assert_eq!(cells, ["Sheet1.A4"]);
    }
}
