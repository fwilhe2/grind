// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The file a document came from, kept so that saving can edit it instead of replacing it (R6):
//! editing one number should be one line of `git diff`.
//!
//! The reader keeps the bytes and where each sheet's rows, columns, charts and names sit in them
//! ([`Table`]); `model::Provenance` on each sheet says what changed. The writer (`odf::write`'s
//! `plan`) serialises what changed into those ranges, and every other byte is the file's own.
//!
//! * In a row that changed, the cells that did not keep their bytes. A repeated cell
//!   (`table:number-columns-repeated`) is split into the run before, the changed cell and the run
//!   after ([`Cell::cols`]), and a repeated row likewise.
//! * The table's start tag, columns and charts are rewritten only when they changed.
//! * A package splices its `content.xml` ([`Source::bytes`]) and rebuilds the archive from its own
//!   entries ([`Source::package`]).
//!
//! Rows and columns put in or taken out are put into or taken out of the file first
//! (`super::moved`), so these ranges are always where the model's cells are.
//!
//! Everything outside `office:body` is the file's own (`grind_core::odf::envelope::merge`). What a
//! save still cannot carry is an `Error::WouldLose`, and every save is read back and compared
//! before it replaces anything.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use super::write::Form;

/// The bytes a document was read from, plus where its cells are in them.
#[derive(Clone, Debug)]
pub struct Source {
    /// Which physical form those bytes are. Splicing is refused for any other, so a `.fods` saved
    /// as `.ods` regenerates.
    pub form: Form,
    /// The file exactly as it was read. For the flat form this is also `content.xml`, which
    /// is why the ranges below index straight into it.
    pub bytes: Vec<u8>,
    /// The whole archive, when the document came from a package — [`Source::bytes`] is then
    /// its `content.xml`. Every other entry is written back from here on save
    /// (`grind_core::odf::envelope::repackage`).
    pub package: Option<Vec<u8>>,
    /// The document's locale as the file stated it, so a save changes the default cell style's
    /// language only when it changed.
    pub locale: Option<crate::locale::Locale>,
    /// The package directories holding the charts the model read (`Object 1`, …): what a
    /// regenerating save replaces, every other directory being kept.
    pub chart_parts: Vec<String>,
    /// Every `table:table` of the file, in file order — what a regenerating save splices a
    /// sheet back into (`model::Provenance::table` is the index here).
    pub tables: Vec<Table>,
    /// The children of `office:spreadsheet` that are not tables, each with what it is: the
    /// prelude ahead of the first table and the epilogue after the last, carried verbatim
    /// unless the model owns and changed them.
    pub parts: Vec<Part>,
    /// The content of `office:spreadsheet` — between its start tag and its end tag.
    pub body: Option<Range<usize>>,
    /// The rows and columns the file's view settings freeze, by the sheet name they are filed
    /// under (`doc/ods-format.md` §3.7).
    pub frozen: HashMap<String, (u32, u32)>,
    /// The rules its cells name for what they accept.
    pub validations: Vec<NamedValidation>,
}

/// A `table:content-validation` of the file.
#[derive(Clone, Debug)]
pub struct NamedValidation {
    pub name: String,
    pub range: Range<usize>,
    /// The sheet its base cell is on.
    pub sheet: Option<String>,
    /// What it says, covering nothing.
    pub rule: crate::validation::Validation,
}

/// One `table:table` of the file, and where everything a save may replace sits inside it.
#[derive(Clone, Debug, Default)]
pub struct Table {
    /// `table:name`, as the file has it.
    pub name: String,
    /// The whole element.
    pub range: Range<usize>,
    /// Its start tag.
    pub start: Range<usize>,
    /// The start tag's attributes other than `table:name`, verbatim — the table's style (and
    /// with it, its master page), print ranges, protection.
    pub keep: String,
    /// `table:shapes` — where the sheet's charts are.
    pub shapes: Option<Range<usize>>,
    /// `office:forms` — the sheet's form controls, its checkboxes among them.
    pub forms: Option<Range<usize>>,
    /// Each `form:checkbox` element in it, by its identifier.
    pub checkbox_elements: HashMap<String, Range<usize>>,
    /// Where a new checkbox goes: just before the end tag of the first `form:form`.
    pub form_end: Option<usize>,
    /// Every checkbox as it was read — the cell it was placed in, its identifier and what it
    /// said — so a save copies an unchanged one's own element and changes only the rest.
    pub checkboxes: std::collections::BTreeMap<crate::model::Pos, (String, crate::model::Checkbox)>,
    /// The column declarations: every `table:table-column` and column group directly in the
    /// table, in order.
    pub columns: Vec<Range<usize>>,
    /// Every row element, wherever it sits (inside a header-row or row group too), in order.
    pub rows: Vec<RowElement>,
    /// Sheet-local `table:named-expressions`, and the names in it.
    pub names: Option<(Range<usize>, Vec<String>)>,
    /// `table:default-cell-style-name` by column run, as declared — kept by a save that
    /// rewrites the column declarations, since the model does not carry it.
    pub column_defaults: Vec<(Range<u32>, Option<String>)>,
    /// The runs of columns too long for the model to hold ([`crate::MAX_TRACK_RUN`]), with the
    /// attributes that size or hide them, for a save that rewrites the column declarations.
    pub long_columns: Vec<(Range<u32>, String)>,
    /// LibreOffice's own copy of the sheet's conditional formats
    /// (`calcext:conditional-formats`, `doc/ods-format.md` §3.6) — stale once a save changes
    /// the rules, when the conditions the model reads are taken out of it.
    pub conditional_formats: Option<Range<usize>>,
    /// The rows and the columns a page starts at (`fo:break-before="page"`), as read.
    pub breaks: (BTreeSet<u32>, BTreeSet<u32>),
    /// The charts read, in the file's order: those of `table:shapes`, then those in cells.
    pub charts: Vec<ReadChart>,
}

/// A chart of the file: as read, and where it stands.
#[derive(Clone, Debug)]
pub struct ReadChart {
    pub chart: crate::chart::Chart,
    /// Its `draw:frame`.
    pub frame: Range<usize>,
    /// The package directory of its document (`Object 1`, …).
    pub part: Option<String>,
    /// Whether the frame sits in a cell rather than in `table:shapes`.
    pub in_cell: bool,
}

impl Table {
    /// The default cell style the file declared for `col`.
    #[must_use]
    pub(crate) fn column_default(&self, col: u32) -> Option<&str> {
        self.column_defaults
            .iter()
            .find(|(cols, _)| cols.contains(&col))
            .and_then(|(_, style)| style.as_deref())
    }

    /// What the file said of `col` in a run the model does not hold.
    #[must_use]
    pub(crate) fn long_column(&self, col: u32) -> Option<&str> {
        self.long_columns
            .iter()
            .find(|(cols, _)| cols.contains(&col))
            .map(|(_, attributes)| attributes.as_str())
    }
}

/// One `table:table-row` of the file.
#[derive(Clone, Debug)]
pub struct RowElement {
    /// The whole element.
    pub range: Range<usize>,
    /// Its start tag.
    pub start: Range<usize>,
    /// The first row it stands for, and how many (`table:number-rows-repeated`).
    pub first: u32,
    pub repeat: u32,
}

/// What a non-table child of `office:spreadsheet` is, as far as a save cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    NamedExpressions,
    DatabaseRanges,
    ContentValidations,
    LabelRanges,
    /// Anything else — a data pilot, a vendor's own.
    Other,
}

/// One non-table child of `office:spreadsheet`.
#[derive(Clone, Debug)]
pub struct Part {
    pub kind: PartKind,
    pub range: Range<usize>,
}

/// One cell element of the source file.
#[derive(Clone, Debug)]
pub(crate) struct Cell {
    /// The element's extent in [`Source::bytes`], start tag through end tag.
    pub range: Range<usize>,
    /// The columns it stands for — one column, or the run a
    /// `table:number-columns-repeated` covers.
    pub cols: Range<u32>,
    /// Every attribute of the original element the writer does not produce itself, spelled as the
    /// file spelled it. `table:style-name="ce7"` must survive because the style lives in a part
    /// nothing here models, and `table:number-columns-spanned` because writing a number must not
    /// un-merge a cell. See [`kept_attributes`].
    pub keep: String,
}

/// The attributes of a cell's start tag minus the ones the writer produces from the model, sliced
/// verbatim rather than re-serialised (which would respell them in our prefixes).
///
/// Dropped: what the writer always emits (value, type, formula, repeat count), and what describes
/// a value that is no longer true once it changes (`office:currency`, LibreOffice's `calcext:`
/// mirror of the value type).
#[must_use]
pub(crate) fn kept_attributes(start_tag: &[u8]) -> String {
    grind_core::odf::envelope::attributes_except(start_tag, &DROP)
}

/// What [`kept_attributes`] drops: what the writer always emits, and what describes a value
/// that is no longer the cell's.
pub(crate) const DROP: [&str; 12] = [
    "office:value-type",
    "office:value",
    "office:date-value",
    "office:time-value",
    "office:boolean-value",
    "office:string-value",
    "office:currency",
    "table:formula",
    "table:number-matrix-columns-spanned",
    "table:number-matrix-rows-spanned",
    "table:number-columns-repeated",
    "calcext:value-type",
];

impl Source {
    #[must_use]
    pub fn new(form: Form, bytes: Vec<u8>) -> Self {
        Self {
            form,
            bytes,
            package: None,
            locale: None,
            chart_parts: Vec::new(),
            tables: Vec::new(),
            parts: Vec::new(),
            body: None,
            frozen: HashMap::new(),
            validations: Vec::new(),
        }
    }
}
