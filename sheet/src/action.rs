// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Actions: the only way the document changes, and the whole of undo/redo. Applying an action
//! returns its inverse; the undo stack is a stack of inverses, and no shell implements history of
//! its own.

use grind_core::tr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::chart::Chart;
use crate::model::{CellValue, Document, Move, Pos, Sheet};
use crate::numfmt::Format;
use crate::print::Print;
use crate::style::CellStyle;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    SetCell {
        sheet: usize,
        pos: Pos,
        value: CellValue,
    },
    /// A formula and its cached value, set together: a formula without a cached value renders
    /// blank in LibreOffice (`doc/ods-format.md` §4). `formula: None` leaves a plain value cell,
    /// the inverse of setting a formula on one.
    SetFormula {
        sheet: usize,
        pos: Pos,
        formula: Option<String>,
        value: CellValue,
    },
    /// A cell's number format, `None` being General (`doc/ods-format.md` §5.2). Display only: no
    /// value moves.
    SetFormat {
        sheet: usize,
        pos: Pos,
        format: Option<Arc<Format>>,
    },
    /// Whether a cell's number is a date or a time ([`crate::model::NumberKind`]), `None` a plain
    /// number — what moves with a value that a sort moves.
    SetKind {
        sheet: usize,
        pos: Pos,
        kind: Option<crate::model::NumberKind>,
    },
    /// A cell's styling (`doc/ods-format.md` §5.1), separate from its format since one changes
    /// without the other.
    SetStyle {
        sheet: usize,
        pos: Pos,
        style: Option<Arc<CellStyle>>,
    },
    /// A column's `style:column-width`, `None` back to the default (§5.4) — its own action since a
    /// column style is a different `style:style` family from a cell's.
    SetColWidth {
        sheet: usize,
        col: u32,
        width: Option<String>,
    },
    /// A row's `style:row-height` — the twin of [`Action::SetColWidth`] — and whether it measures
    /// the row's content ([`Sheet::row_measured`]), which only an undo restores.
    SetRowHeight {
        sheet: usize,
        row: u32,
        height: Option<String>,
        #[serde(default)]
        measured: bool,
    },
    /// A column hidden or shown by hand (`table:visibility="collapse"`, §5.4).
    SetColHidden {
        sheet: usize,
        col: u32,
        hidden: bool,
    },
    /// The row twin of [`Action::SetColHidden`].
    SetRowHidden {
        sheet: usize,
        row: u32,
        hidden: bool,
    },
    /// A sheet's autofilter (§9.4), `None` removing it. Boxed, as much the largest variant.
    SetFilter {
        sheet: usize,
        filter: Option<Box<crate::filter::Filter>>,
    },
    /// A merged range starting at `anchor` (rng:16102), `None` removing it. It must not overlap
    /// another, so `App::merge` removes overlapping ones first in the same batch.
    SetMerge {
        sheet: usize,
        anchor: Pos,
        span: Option<crate::model::Span>,
    },
    /// The formula in `anchor` made an array formula over `span` (rng:16102), `None` making it a
    /// plain one again. It must not overlap another.
    SetMatrix {
        sheet: usize,
        anchor: Pos,
        span: Option<crate::model::Span>,
    },
    /// A checkbox drawn in `pos` (`doc/ods-format.md` §3.5), `None` removing it. Ticking a linked
    /// one is a [`Action::SetCell`] on the linked cell.
    SetCheckbox {
        sheet: usize,
        pos: Pos,
        checkbox: Option<Box<crate::model::Checkbox>>,
    },
    /// The comment on `pos` (`doc/ods-format.md` §3.9), `None` removing it.
    SetComment {
        sheet: usize,
        pos: Pos,
        comment: Option<Arc<crate::model::Comment>>,
    },
    /// The links in the text of `pos` (`doc/ods-format.md` §3.10), all of them.
    SetLinks {
        sheet: usize,
        pos: Pos,
        links: Vec<crate::model::Hyperlink>,
    },
    /// What a sheet's cells accept ([`crate::validation`]), the whole list.
    SetValidations {
        sheet: usize,
        validations: Vec<crate::validation::Validation>,
    },
    /// A sheet's conditional-format rules, the whole list (`doc/conditional-format.md` §2):
    /// changing one rule changes what its neighbours mean.
    SetRules {
        sheet: usize,
        rules: Vec<crate::rule::Rule>,
    },
    /// A sheet's data bars ([`crate::DataBar`]), the whole list: a cell in several has the first.
    SetBars {
        sheet: usize,
        bars: Vec<crate::bar::DataBar>,
    },
    /// A named expression (§5.11), `None` deleting it — document-level. See [`Document::names`]
    /// for its key and spelling.
    SetName {
        name: String,
        expression: Option<String>,
    },
    /// The document's own locale ([`Document::locale`]), `None` removing it; it changes how every
    /// unmarked number is spelled.
    SetLocale {
        locale: Option<grind_core::locale::Locale>,
    },
    /// The properties set since the document was read ([`Document::meta`]), all of them.
    SetMeta { meta: grind_core::odf::MetaChanges },
    /// Insert a sheet at `index`, carrying everything on it — the inverse of
    /// [`Action::RemoveSheet`].
    InsertSheet { index: usize, sheet: Box<Sheet> },
    /// Remove the sheet at `index`, cells and all.
    RemoveSheet { index: usize },
    /// Move the sheet at `from` so it is at `to`, the sheets between shifting over by one.
    MoveSheet { from: usize, to: usize },
    /// Hide or show the sheet at `index` ([`Sheet::hidden`]).
    SetSheetHidden { index: usize, hidden: bool },
    /// How many rows and columns of a sheet stay put while the rest scrolls ([`Sheet::frozen`]).
    SetFrozen { sheet: usize, rows: u32, cols: u32 },
    /// What a sheet prints ([`Sheet::print`]).
    SetPrint { sheet: usize, print: Box<Print> },
    /// Rename the sheet at `index` (`table:name`). References to it are rewritten by separate
    /// actions ([`crate::App::rename_sheet`]).
    RenameSheet { index: usize, name: String },
    /// Insert a chart at `index` in a sheet's list; the list's length appends.
    InsertChart {
        sheet: usize,
        index: usize,
        chart: Box<Chart>,
    },
    /// Remove the chart at `index` on a sheet.
    RemoveChart { sheet: usize, index: usize },
    /// Move or resize the chart at `index` — `svg:x`/`svg:y`/`svg:width`/`svg:height` together, as
    /// a drag commits them.
    ReshapeChart {
        sheet: usize,
        index: usize,
        x: String,
        y: String,
        width: String,
        height: String,
    },
    /// Replace the chart at `index` wholesale, one undo step: its kind, ranges, colours and axes,
    /// which depend on each other (a series' range decides how many points it colours). Position
    /// is [`Action::ReshapeChart`]'s.
    ReplaceChart {
        sheet: usize,
        index: usize,
        chart: Box<Chart>,
    },
    /// `count` empty rows before row `at`, everything below moved down with its row
    /// (`doc/insert-rows.md`); `kinds` are dates and times put back in them, which is how undoing
    /// [`Action::RemoveRows`] restores what it took. References are rewritten by separate
    /// actions ([`crate::App::insert_rows`]).
    InsertRows {
        sheet: usize,
        at: u32,
        count: u32,
        kinds: Vec<(Pos, crate::model::NumberKind)>,
    },
    /// Rows `at..at + count` taken out, everything below moved up. Applied to rows already
    /// cleared ([`crate::App::delete_rows`]), so it only moves.
    RemoveRows { sheet: usize, at: u32, count: u32 },
    /// [`Action::InsertRows`] for columns.
    InsertCols {
        sheet: usize,
        at: u32,
        count: u32,
        kinds: Vec<(Pos, crate::model::NumberKind)>,
    },
    /// [`Action::RemoveRows`] for columns.
    RemoveCols { sheet: usize, at: u32, count: u32 },
    /// Many changes, one undo step — a whole recalculation, a paste.
    Batch(Vec<Action>),
}

impl Action {
    /// Where the cell at `pos` of `sheet` is after it, or `None` for one it takes out with its row
    /// or column.
    pub(crate) fn carries(&self, sheet: usize, pos: Pos) -> Option<Pos> {
        let (on, columns, at, count, inserted) = match *self {
            Action::InsertRows {
                sheet, at, count, ..
            } => (sheet, false, at, count, true),
            Action::RemoveRows { sheet, at, count } => (sheet, false, at, count, false),
            Action::InsertCols {
                sheet, at, count, ..
            } => (sheet, true, at, count, true),
            Action::RemoveCols { sheet, at, count } => (sheet, true, at, count, false),
            Action::Batch(ref actions) => {
                return (actions.iter()).try_fold(pos, |pos, action| action.carries(sheet, pos));
            }
            _ => return Some(pos),
        };
        let moved = Move {
            columns,
            at,
            count,
            inserted,
        };
        if on == sheet {
            moved.carries(pos)
        } else {
            Some(pos)
        }
    }
}

/// The cells an action changes, as one rectangle on one sheet — what a shell lights up after an
/// undo. `end` is inclusive; a whole row or column runs to the sheet's last column or row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footprint {
    pub sheet: usize,
    pub start: Pos,
    pub end: Pos,
}

impl Footprint {
    fn cell(sheet: usize, pos: Pos) -> Self {
        Self {
            sheet,
            start: pos,
            end: pos,
        }
    }

    fn spanned(sheet: usize, anchor: Pos, span: Option<crate::model::Span>) -> Self {
        let span = span.unwrap_or(crate::model::Span { cols: 1, rows: 1 });
        Self {
            sheet,
            start: anchor,
            end: Pos::new(
                anchor.row + span.rows.max(1) - 1,
                anchor.col + span.cols.max(1) - 1,
            ),
        }
    }

    pub(crate) fn rows(sheet: usize, at: u32, count: u32) -> Self {
        Self {
            sheet,
            start: Pos::new(at, 0),
            end: Pos::new(at + count.max(1) - 1, crate::MAX_COLS - 1),
        }
    }

    pub(crate) fn cols(sheet: usize, at: u32, count: u32) -> Self {
        Self {
            sheet,
            start: Pos::new(0, at),
            end: Pos::new(crate::MAX_ROWS - 1, at + count.max(1) - 1),
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            sheet: self.sheet,
            start: Pos::new(
                self.start.row.min(other.start.row),
                self.start.col.min(other.start.col),
            ),
            end: Pos::new(
                self.end.row.max(other.end.row),
                self.end.col.max(other.end.col),
            ),
        }
    }

    /// The cell to scroll to so this is seen, from a cursor at `active` on its sheet: none when
    /// the cursor is inside already, else the top-left corner — except that whole rows keep the
    /// cursor's column and whole columns its row.
    #[must_use]
    pub fn reveal(&self, active: Pos) -> Option<Pos> {
        if self.contains(self.sheet, active.row, active.col) {
            return None;
        }
        let all_rows = self.start.row == 0 && self.end.row >= crate::MAX_ROWS - 1;
        let all_cols = self.start.col == 0 && self.end.col >= crate::MAX_COLS - 1;
        Some(Pos::new(
            if all_rows { active.row } else { self.start.row },
            if all_cols { active.col } else { self.start.col },
        ))
    }

    /// Whether `(row, col)` is inside, on `sheet`.
    #[must_use]
    pub fn contains(&self, sheet: usize, row: u32, col: u32) -> bool {
        self.sheet == sheet
            && (self.start.row..=self.end.row).contains(&row)
            && (self.start.col..=self.end.col).contains(&col)
    }
}

/// What one history entry did, as a menu says it after *Undo* or *Redo*.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Deed {
    Typing,
    Formatting,
    Changes,
    Size,
    Hide,
    Show,
    Merge,
    Unmerge,
    InsertRows,
    DeleteRows,
    InsertColumns,
    DeleteColumns,
    InsertSheet,
    DeleteSheet,
    HideSheet,
    ShowSheet,
    RenameSheet,
    MoveSheet,
    Freeze,
    Print,
    InsertChart,
    DeleteChart,
    ChartChange,
    Filter,
    Rules,
    Validation,
    Name,
    Locale,
    Properties,
}

impl Deed {
    /// The deed `inverse` takes back — what an undo entry, which is an inverse, undoes.
    fn undone(self) -> Self {
        match self {
            Self::Hide => Self::Show,
            Self::Show => Self::Hide,
            Self::Merge => Self::Unmerge,
            Self::Unmerge => Self::Merge,
            Self::InsertRows => Self::DeleteRows,
            Self::DeleteRows => Self::InsertRows,
            Self::InsertColumns => Self::DeleteColumns,
            Self::DeleteColumns => Self::InsertColumns,
            Self::InsertSheet => Self::DeleteSheet,
            Self::DeleteSheet => Self::InsertSheet,
            Self::HideSheet => Self::ShowSheet,
            Self::ShowSheet => Self::HideSheet,
            Self::InsertChart => Self::DeleteChart,
            Self::DeleteChart => Self::InsertChart,
            same => same,
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Self::Typing => tr!("Typing"),
            Self::Formatting => tr!("Formatting"),
            Self::Changes => tr!("Changes"),
            Self::Size => tr!("Resize"),
            Self::Hide => tr!("Hide"),
            Self::Show => tr!("Show"),
            Self::Merge => tr!("Merge"),
            Self::Unmerge => tr!("Unmerge"),
            Self::InsertRows | Self::InsertColumns => tr!("Insert"),
            Self::DeleteRows | Self::DeleteColumns => tr!("Delete"),
            Self::InsertSheet => tr!("Insert Sheet"),
            Self::DeleteSheet => tr!("Delete Sheet"),
            Self::HideSheet => tr!("Hide Sheet"),
            Self::ShowSheet => tr!("Show Sheet"),
            Self::RenameSheet => tr!("Rename Sheet"),
            Self::MoveSheet => tr!("Move Sheet"),
            Self::Freeze => tr!("Freeze"),
            Self::Print => tr!("Print Settings"),
            Self::InsertChart => tr!("Insert Chart"),
            Self::DeleteChart => tr!("Delete Chart"),
            Self::ChartChange => tr!("Chart Change"),
            Self::Filter => tr!("Filter"),
            Self::Rules => tr!("Conditional Formatting"),
            Self::Validation => tr!("Validation"),
            Self::Name => tr!("Name Change"),
            Self::Locale => tr!("Locale Change"),
            Self::Properties => tr!("Properties"),
        }
    }

    /// How much a batch's name owes to this part: a row inserted outranks the cells it moved.
    fn weight(self) -> u8 {
        match self {
            Self::Typing => 0,
            Self::Formatting | Self::Size => 1,
            Self::Changes => 2,
            _ => 3,
        }
    }
}

impl Action {
    /// What applying this does, or for a batch the deed that names it.
    fn deed(&self) -> Deed {
        match self {
            Self::SetCell { .. }
            | Self::SetFormula { .. }
            | Self::SetKind { .. }
            | Self::SetCheckbox { .. }
            | Self::SetComment { .. }
            | Self::SetLinks { .. }
            | Self::SetMatrix { .. } => Deed::Typing,
            Self::SetFormat { .. } | Self::SetStyle { .. } => Deed::Formatting,
            Self::SetColWidth { .. } | Self::SetRowHeight { .. } => Deed::Size,
            Self::SetColHidden { hidden, .. } | Self::SetRowHidden { hidden, .. } => {
                if *hidden {
                    Deed::Hide
                } else {
                    Deed::Show
                }
            }
            Self::SetMerge { span, .. } => {
                if span.is_some() {
                    Deed::Merge
                } else {
                    Deed::Unmerge
                }
            }
            Self::InsertRows { .. } => Deed::InsertRows,
            Self::RemoveRows { .. } => Deed::DeleteRows,
            Self::InsertCols { .. } => Deed::InsertColumns,
            Self::RemoveCols { .. } => Deed::DeleteColumns,
            Self::InsertSheet { .. } => Deed::InsertSheet,
            Self::RemoveSheet { .. } => Deed::DeleteSheet,
            Self::MoveSheet { .. } => Deed::MoveSheet,
            Self::SetSheetHidden { hidden, .. } => {
                if *hidden {
                    Deed::HideSheet
                } else {
                    Deed::ShowSheet
                }
            }
            Self::RenameSheet { .. } => Deed::RenameSheet,
            Self::SetFrozen { .. } => Deed::Freeze,
            Self::SetPrint { .. } => Deed::Print,
            Self::InsertChart { .. } => Deed::InsertChart,
            Self::RemoveChart { .. } => Deed::DeleteChart,
            Self::ReshapeChart { .. } | Self::ReplaceChart { .. } => Deed::ChartChange,
            Self::SetFilter { .. } => Deed::Filter,
            Self::SetRules { .. } | Self::SetBars { .. } => Deed::Rules,
            Self::SetValidations { .. } => Deed::Validation,
            Self::SetName { .. } => Deed::Name,
            Self::SetLocale { .. } => Deed::Locale,
            Self::SetMeta { .. } => Deed::Properties,
            Self::Batch(parts) => {
                let deeds: Vec<Deed> = parts.iter().map(Self::deed).collect();
                let typed = deeds.contains(&Deed::Typing);
                let formatted = deeds.contains(&Deed::Formatting);
                match deeds.iter().copied().max_by_key(|deed| deed.weight()) {
                    Some(Deed::Typing | Deed::Formatting) if typed && formatted => Deed::Changes,
                    Some(deed) => deed,
                    None => Deed::Changes,
                }
            }
        }
    }

    /// This history entry as *Undo* or *Redo* goes on to name it — `Typing in B4`, `Insert
    /// rows 4–6`. `undoing` says it sits on the undo stack, where it is the inverse of what was
    /// done and is named for that.
    pub(crate) fn name(&self, undoing: bool) -> String {
        let deed = if undoing {
            self.deed().undone()
        } else {
            self.deed()
        };
        let place = self
            .footprint()
            .map(|footprint| crate::a1::place(&footprint));
        let Some(place) = place else {
            return deed.noun().to_owned();
        };
        match deed {
            Deed::Typing => tr!("Typing in {place}", place = place),
            Deed::Formatting => tr!("Formatting of {place}", place = place),
            Deed::Changes => tr!("Changes of {place}", place = place),
            Deed::Size => tr!("Resize {place}", place = place),
            Deed::Hide => tr!("Hide {place}", place = place),
            Deed::Show => tr!("Show {place}", place = place),
            Deed::Merge => tr!("Merge {place}", place = place),
            Deed::Unmerge => tr!("Unmerge {place}", place = place),
            Deed::InsertRows | Deed::InsertColumns => tr!("Insert {place}", place = place),
            Deed::DeleteRows | Deed::DeleteColumns => tr!("Delete {place}", place = place),
            _ => deed.noun().to_owned(),
        }
    }

    /// Where this action lands, or `None` for one with no place in a grid — a name, the locale,
    /// a whole sheet, a chart. A batch is the rectangle round its parts on its first one's sheet.
    pub(crate) fn footprint(&self) -> Option<Footprint> {
        match self {
            Self::SetCell { sheet, pos, .. }
            | Self::SetFormula { sheet, pos, .. }
            | Self::SetFormat { sheet, pos, .. }
            | Self::SetKind { sheet, pos, .. }
            | Self::SetStyle { sheet, pos, .. }
            | Self::SetCheckbox { sheet, pos, .. }
            | Self::SetComment { sheet, pos, .. }
            | Self::SetLinks { sheet, pos, .. } => Some(Footprint::cell(*sheet, *pos)),
            Self::SetMerge {
                sheet,
                anchor,
                span,
            }
            | Self::SetMatrix {
                sheet,
                anchor,
                span,
            } => Some(Footprint::spanned(*sheet, *anchor, *span)),
            Self::SetColWidth { sheet, col, .. } | Self::SetColHidden { sheet, col, .. } => {
                Some(Footprint::cols(*sheet, *col, 1))
            }
            Self::SetRowHeight { sheet, row, .. } | Self::SetRowHidden { sheet, row, .. } => {
                Some(Footprint::rows(*sheet, *row, 1))
            }
            Self::InsertRows {
                sheet, at, count, ..
            }
            | Self::RemoveRows { sheet, at, count } => Some(Footprint::rows(*sheet, *at, *count)),
            Self::InsertCols {
                sheet, at, count, ..
            }
            | Self::RemoveCols { sheet, at, count } => Some(Footprint::cols(*sheet, *at, *count)),
            Self::Batch(parts) => {
                let mut prints = parts.iter().filter_map(Self::footprint);
                let first = prints.next()?;
                Some(
                    prints
                        .filter(|p| p.sheet == first.sheet)
                        .fold(first, Footprint::union),
                )
            }
            Self::SetFilter { .. }
            | Self::SetRules { .. }
            | Self::SetBars { .. }
            | Self::SetValidations { .. }
            | Self::SetName { .. }
            | Self::SetLocale { .. }
            | Self::SetMeta { .. }
            | Self::InsertSheet { .. }
            | Self::RemoveSheet { .. }
            | Self::MoveSheet { .. }
            | Self::SetSheetHidden { .. }
            | Self::SetFrozen { .. }
            | Self::SetPrint { .. }
            | Self::RenameSheet { .. }
            | Self::InsertChart { .. }
            | Self::RemoveChart { .. }
            | Self::ReshapeChart { .. }
            | Self::ReplaceChart { .. } => None,
        }
    }
}

/// `undo` for a cell whose links went with its text, bringing them back too.
fn relinked(undo: Action, sheet: usize, pos: Pos, links: Vec<crate::model::Hyperlink>) -> Action {
    if links.is_empty() {
        return undo;
    }
    Action::Batch(vec![undo, Action::SetLinks { sheet, pos, links }])
}

impl Document {
    /// Apply `action`, returning the action that undoes it, or `None` if it names a sheet that
    /// does not exist.
    #[must_use]
    pub fn apply(&mut self, action: Action) -> Option<Action> {
        self.note(&action);
        self.edits.settled = (self.edits.settled.take())
            .and_then(|mut settled| settled.outlives(&action, self).then_some(settled));
        match action {
            Action::SetCell { sheet, pos, value } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.get(pos);
                let links = s.take_links(pos, &value);
                s.set(pos, value);
                let undo = Action::SetCell {
                    sheet,
                    pos,
                    value: previous,
                };
                Some(relinked(undo, sheet, pos, links))
            }
            Action::SetFormula {
                sheet,
                pos,
                formula,
                value,
            } => {
                let s = self.sheet_mut(sheet)?;
                let previous = Action::SetFormula {
                    sheet,
                    pos,
                    formula: s.formula(pos).map(str::to_owned),
                    value: s.get(pos),
                };
                let to = formula.is_none().then_some(&value);
                let links = s.take_links(pos, to.unwrap_or(&CellValue::Empty));
                match formula {
                    Some(f) => s.set_formula(pos, f),
                    None => s.clear_formula(pos),
                }
                s.set(pos, value);
                Some(relinked(previous, sheet, pos, links))
            }
            Action::SetFormat { sheet, pos, format } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.format_shared(pos);
                match format {
                    Some(f) => s.set_format_shared(pos, f),
                    None => s.clear_format(pos),
                }
                Some(Action::SetFormat {
                    sheet,
                    pos,
                    format: previous,
                })
            }
            Action::SetKind { sheet, pos, kind } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.kind(pos);
                s.put_kind(pos, kind);
                Some(Action::SetKind {
                    sheet,
                    pos,
                    kind: previous,
                })
            }
            Action::SetStyle { sheet, pos, style } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.style_shared(pos);
                match style {
                    Some(style) => s.set_style_shared(pos, style),
                    None => s.clear_style(pos),
                }
                Some(Action::SetStyle {
                    sheet,
                    pos,
                    style: previous,
                })
            }
            Action::SetColWidth { sheet, col, width } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.col_width(col).map(str::to_owned);
                s.set_col_width(col, width);
                Some(Action::SetColWidth {
                    sheet,
                    col,
                    width: previous,
                })
            }
            Action::SetRowHeight {
                sheet,
                row,
                height,
                measured,
            } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.row_height(row).map(str::to_owned);
                let was_measured = s.row_measured(row);
                match height {
                    Some(height) if measured => s.set_row_measured(row, height),
                    height => s.set_row_height(row, height),
                }
                Some(Action::SetRowHeight {
                    sheet,
                    row,
                    height: previous,
                    measured: was_measured,
                })
            }
            Action::SetColHidden { sheet, col, hidden } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.col_hidden(col);
                s.set_col_hidden(col, hidden);
                Some(Action::SetColHidden {
                    sheet,
                    col,
                    hidden: previous,
                })
            }
            Action::SetRowHidden { sheet, row, hidden } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.row_manually_hidden(row);
                s.set_row_hidden(row, hidden);
                Some(Action::SetRowHidden {
                    sheet,
                    row,
                    hidden: previous,
                })
            }
            Action::SetMerge {
                sheet,
                anchor,
                span,
            } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s
                    .merge_at(anchor)
                    .filter(|(at, _)| *at == anchor)
                    .map(|(_, span)| span);
                s.set_merge(anchor, span);
                Some(Action::SetMerge {
                    sheet,
                    anchor,
                    span: previous,
                })
            }
            Action::SetMatrix {
                sheet,
                anchor,
                span,
            } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s
                    .matrix_at(anchor)
                    .filter(|(at, _)| *at == anchor)
                    .map(|(_, span)| span);
                s.set_matrix(anchor, span);
                Some(Action::SetMatrix {
                    sheet,
                    anchor,
                    span: previous,
                })
            }
            Action::SetCheckbox {
                sheet,
                pos,
                checkbox,
            } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.checkbox(pos).cloned().map(Box::new);
                s.set_checkbox(pos, checkbox.map(|c| *c));
                Some(Action::SetCheckbox {
                    sheet,
                    pos,
                    checkbox: previous,
                })
            }
            Action::SetComment {
                sheet,
                pos,
                comment,
            } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.comment(pos).cloned().map(Arc::new);
                s.set_comment(pos, comment);
                Some(Action::SetComment {
                    sheet,
                    pos,
                    comment: previous,
                })
            }
            Action::SetLinks { sheet, pos, links } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.links_at(pos).to_vec();
                s.set_links(pos, &links);
                Some(Action::SetLinks {
                    sheet,
                    pos,
                    links: previous,
                })
            }
            Action::SetRules { sheet, rules } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.rules().to_vec();
                s.set_rules(rules);
                Some(Action::SetRules {
                    sheet,
                    rules: previous,
                })
            }
            Action::SetBars { sheet, bars } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.bars().to_vec();
                s.set_bars(bars);
                Some(Action::SetBars {
                    sheet,
                    bars: previous,
                })
            }
            Action::SetValidations { sheet, validations } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.validations().to_vec();
                s.set_validations(validations);
                Some(Action::SetValidations {
                    sheet,
                    validations: previous,
                })
            }
            Action::SetFilter { sheet, filter } => {
                let s = self.sheet_mut(sheet)?;
                let previous = s.filter().cloned().map(Box::new);
                s.set_filter(filter.map(|f| *f));
                Some(Action::SetFilter {
                    sheet,
                    filter: previous,
                })
            }
            Action::SetName { name, expression } => {
                let key = name.to_lowercase();
                let spelled = self.name_spelling(&key).to_owned();
                let previous = match expression {
                    Some(e) => {
                        self.name_spell(&name);
                        self.names.insert(key, e)
                    }
                    None => self.names.remove(&key),
                };
                Some(Action::SetName {
                    name: spelled,
                    expression: previous,
                })
            }
            Action::SetLocale { locale } => Some(Action::SetLocale {
                locale: std::mem::replace(&mut self.locale, locale),
            }),
            Action::SetMeta { meta } => Some(Action::SetMeta {
                meta: std::mem::replace(&mut self.meta, meta),
            }),
            // These shift every later sheet index. The undo stack survives it because it is
            // strictly ordered: an older entry is applied only after this one is undone and its
            // indices are back.
            Action::InsertSheet { index, sheet } => {
                if index > self.sheets.len() {
                    return None;
                }
                self.sheets.insert(index, *sheet);
                Some(Action::RemoveSheet { index })
            }
            Action::RemoveSheet { index } => {
                if index >= self.sheets.len() {
                    return None;
                }
                let sheet = self.sheets.remove(index);
                Some(Action::InsertSheet {
                    index,
                    sheet: Box::new(sheet),
                })
            }
            Action::MoveSheet { from, to } => {
                if from >= self.sheets.len() || to >= self.sheets.len() {
                    return None;
                }
                let sheet = self.sheets.remove(from);
                self.sheets.insert(to, sheet);
                Some(Action::MoveSheet { from: to, to: from })
            }
            Action::InsertRows {
                sheet,
                at,
                count,
                kinds,
            } => {
                let s = self.sheet_mut(sheet)?;
                s.insert_rows(at, count);
                for (pos, kind) in kinds {
                    s.set_kind(pos, kind);
                }
                Some(Action::RemoveRows { sheet, at, count })
            }
            Action::RemoveRows { sheet, at, count } => {
                let kinds = self.sheet_mut(sheet)?.remove_rows(at, count);
                Some(Action::InsertRows {
                    sheet,
                    at,
                    count,
                    kinds,
                })
            }
            Action::InsertCols {
                sheet,
                at,
                count,
                kinds,
            } => {
                let s = self.sheet_mut(sheet)?;
                s.insert_cols(at, count);
                for (pos, kind) in kinds {
                    s.set_kind(pos, kind);
                }
                Some(Action::RemoveCols { sheet, at, count })
            }
            Action::RemoveCols { sheet, at, count } => {
                let kinds = self.sheet_mut(sheet)?.remove_cols(at, count);
                Some(Action::InsertCols {
                    sheet,
                    at,
                    count,
                    kinds,
                })
            }
            Action::SetSheetHidden { index, hidden } => {
                let s = self.sheet_mut(index)?;
                let previous = s.hidden();
                s.set_hidden(hidden);
                Some(Action::SetSheetHidden {
                    index,
                    hidden: previous,
                })
            }
            Action::SetFrozen { sheet, rows, cols } => {
                let s = self.sheet_mut(sheet)?;
                let (was_rows, was_cols) = s.frozen();
                s.set_frozen(rows, cols);
                Some(Action::SetFrozen {
                    sheet,
                    rows: was_rows,
                    cols: was_cols,
                })
            }
            Action::SetPrint { sheet, print } => {
                let s = self.sheet_mut(sheet)?;
                let was = Box::new(s.print().clone());
                s.set_print(*print);
                Some(Action::SetPrint { sheet, print: was })
            }
            Action::RenameSheet { index, name } => {
                let s = self.sheet_mut(index)?;
                let previous = std::mem::replace(&mut s.name, name);
                Some(Action::RenameSheet {
                    index,
                    name: previous,
                })
            }
            Action::InsertChart {
                sheet,
                index,
                chart,
            } => {
                let s = self.sheet_mut(sheet)?;
                if index > s.charts().len() {
                    return None;
                }
                s.insert_chart(index, *chart);
                Some(Action::RemoveChart { sheet, index })
            }
            Action::RemoveChart { sheet, index } => {
                let chart = self.sheet_mut(sheet)?.remove_chart(index)?;
                Some(Action::InsertChart {
                    sheet,
                    index,
                    chart: Box::new(chart),
                })
            }
            Action::ReshapeChart {
                sheet,
                index,
                x,
                y,
                width,
                height,
            } => {
                let chart = self.sheet_mut(sheet)?.chart_mut(index)?;
                let previous_x = std::mem::replace(&mut chart.x, x);
                let previous_y = std::mem::replace(&mut chart.y, y);
                let previous_width = std::mem::replace(&mut chart.width, width);
                let previous_height = std::mem::replace(&mut chart.height, height);
                Some(Action::ReshapeChart {
                    sheet,
                    index,
                    x: previous_x,
                    y: previous_y,
                    width: previous_width,
                    height: previous_height,
                })
            }
            Action::ReplaceChart {
                sheet,
                index,
                chart,
            } => {
                let previous = std::mem::replace(self.sheet_mut(sheet)?.chart_mut(index)?, *chart);
                Some(Action::ReplaceChart {
                    sheet,
                    index,
                    chart: Box::new(previous),
                })
            }
            // Applied in order, undone in the opposite order — two cells written in
            // sequence do not commute, so the inverse of `[a, b]` is `[b⁻¹, a⁻¹]`.
            Action::Batch(actions) => {
                // Checked before writing anything: half a batch applied would mutate the document
                // with no inverse to undo it. A session restored against a document with fewer
                // sheets gets here.
                if !actions.iter().all(|a| self.addressable(a)) {
                    return None;
                }
                let mut inverses = Vec::with_capacity(actions.len());
                for action in actions {
                    inverses.push(self.apply(action)?);
                }
                inverses.reverse();
                Some(Action::Batch(inverses))
            }
        }
    }

    /// Record what this action touches, for a save back into the file (`odf::source`), just before it
    /// applies. A batch records nothing itself: each of its actions does when its turn comes, the
    /// ones ahead of it having moved what they move.
    fn note(&mut self, action: &Action) {
        self.touch(action);
        match action {
            Action::SetCell { sheet, pos, .. } | Action::SetFormula { sheet, pos, .. } => {
                self.edits.cells.insert((*sheet, *pos));
            }
            Action::SetFormat { sheet, pos, .. }
            | Action::SetKind { sheet, pos, .. }
            | Action::SetStyle { sheet, pos, .. }
            | Action::SetCheckbox { sheet, pos, .. }
            | Action::SetComment { sheet, pos, .. }
            | Action::SetLinks { sheet, pos, .. }
            | Action::SetMatrix {
                sheet, anchor: pos, ..
            } => {
                self.edits.cells.insert((*sheet, *pos));
                self.edits.only_values = false;
            }
            Action::SetColWidth { .. }
            | Action::SetRowHeight { .. }
            | Action::SetColHidden { .. }
            | Action::SetRowHidden { .. }
            | Action::InsertSheet { .. }
            | Action::RemoveSheet { .. }
            | Action::MoveSheet { .. }
            | Action::RenameSheet { .. }
            | Action::SetSheetHidden { .. }
            | Action::InsertRows { .. }
            | Action::RemoveRows { .. }
            | Action::InsertCols { .. }
            | Action::RemoveCols { .. } => {
                self.edits.only_values = false;
                self.edits.tracks += 1;
            }
            Action::SetFilter { .. }
            | Action::SetPrint { .. }
            | Action::SetMerge { .. }
            | Action::SetRules { .. }
            | Action::SetBars { .. }
            | Action::SetValidations { .. }
            | Action::SetLocale { .. }
            | Action::InsertChart { .. }
            | Action::RemoveChart { .. }
            | Action::ReshapeChart { .. }
            | Action::ReplaceChart { .. } => self.edits.only_values = false,
            Action::SetName { .. } => {
                self.edits.only_values = false;
                self.edits.names = true;
            }
            // The view settings are their own part, patched by any save that finds them different,
            // and the properties are applied to the file after the writer made it (`write_bytes`).
            Action::SetFrozen { .. } | Action::SetMeta { .. } | Action::Batch(_) => {}
        }
    }

    /// Record on the sheet itself what this action touches (`model::Provenance`), so a
    /// regenerating save rewrites exactly that.
    fn touch(&mut self, action: &Action) {
        fn sheet(doc: &mut Document, index: usize) -> Option<&mut crate::model::Provenance> {
            doc.sheets.get_mut(index).map(|s| &mut s.origin)
        }
        match action {
            Action::SetCell { sheet: i, pos, .. } | Action::SetFormula { sheet: i, pos, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.cells.insert(*pos);
                    p.values.insert(*pos);
                }
            }
            Action::SetFormat { sheet: i, pos, .. }
            | Action::SetKind { sheet: i, pos, .. }
            | Action::SetStyle { sheet: i, pos, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.cells.insert(*pos);
                    p.looks.insert(*pos);
                }
            }
            Action::SetRowHeight { sheet: i, row, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.heights.insert(*row);
                }
            }
            Action::SetRowHidden { sheet: i, row, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.rows.insert(*row);
                }
            }
            Action::SetColWidth { sheet: i, .. } | Action::SetColHidden { sheet: i, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.columns = true;
                }
            }
            Action::SetFilter { sheet: i, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.filter = true;
                }
            }
            // Every cell the old rules or the new ones cover is restyled: its style carries the
            // rules that cover it. Which cells those are is asked when saving, since the sheet
            // may have grown by then.
            Action::SetRules { sheet: i, .. } => {
                if let Some(s) = self.sheets.get_mut(*i) {
                    s.touch_rules();
                }
            }
            Action::SetBars { sheet: i, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.bars = true;
                }
                // LibreOffice reads a rule beside a bar only in the bar's spelling, on any sheet
                // (`odf::conditional`), so the first bar writes them all again.
                let source = self.source.as_deref();
                let spelled = |s: &crate::odf::source::Source| {
                    s.tables.iter().any(|t| t.conditional_formats.is_some())
                };
                if source.is_some_and(|source| !spelled(source)) {
                    for s in self.sheets.iter_mut().filter(|s| !s.rules().is_empty()) {
                        s.touch_rules();
                    }
                }
            }
            Action::SetValidations { sheet: i, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.validations = true;
                }
            }
            // The spans are attributes of the cell holding the formula.
            Action::SetMatrix {
                sheet: i, anchor, ..
            } => {
                if let Some(p) = sheet(self, *i) {
                    p.cells.insert(*anchor);
                    p.values.insert(*anchor);
                }
            }
            // The cell holds the control, so it is rewritten, and the sheet's forms with it.
            Action::SetCheckbox { sheet: i, pos, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.cells.insert(*pos);
                    p.values.insert(*pos);
                    p.checkboxes = true;
                }
            }
            // The cell's own content stays the file's, rich text and hyperlinks included.
            Action::SetComment { sheet: i, pos, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.cells.insert(*pos);
                    p.comments.insert(*pos);
                }
            }
            Action::SetLinks { sheet: i, pos, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.cells.insert(*pos);
                    p.links.insert(*pos);
                }
            }
            // Both the merge being replaced and the new one: noted before applying, so the
            // old one's rows are read off the sheet as it still is.
            Action::SetMerge {
                sheet: i,
                anchor,
                span,
            } => {
                let old = self
                    .sheet(*i)
                    .and_then(|s| s.merge_at(*anchor))
                    .filter(|(at, _)| at == anchor)
                    .map(|(_, span)| span);
                if let Some(p) = sheet(self, *i) {
                    for span in [old, *span].into_iter().flatten() {
                        p.merges.extend(anchor.row..=span.end(*anchor).row);
                    }
                    p.merges.insert(anchor.row);
                }
            }
            Action::InsertChart { sheet: i, .. }
            | Action::RemoveChart { sheet: i, .. }
            | Action::ReshapeChart { sheet: i, .. }
            | Action::ReplaceChart { sheet: i, .. } => {
                if let Some(p) = sheet(self, *i) {
                    p.charts = true;
                }
            }
            // A rule's base and a checkbox's link are spelled with their own sheet's name, so a
            // rename respells every one — and another sheet's link to the renamed one is its own
            // action.
            Action::RenameSheet { index, .. } => {
                if let Some(s) = self
                    .sheets
                    .get_mut(*index)
                    .filter(|s| !s.rules().is_empty())
                {
                    s.touch_rules();
                }
                for s in &mut self.sheets {
                    if s.checkboxes().next().is_some() {
                        s.origin.checkboxes = true;
                    }
                    s.origin.validations |= !s.validations().is_empty();
                }
            }
            Action::SetSheetHidden { index, .. } => {
                if let Some(p) = sheet(self, *index) {
                    p.table_style = true;
                }
            }
            Action::SetName { .. }
            | Action::SetLocale { .. }
            | Action::SetMeta { .. }
            | Action::SetFrozen { .. }
            | Action::SetPrint { .. }
            | Action::InsertSheet { .. }
            | Action::RemoveSheet { .. }
            | Action::MoveSheet { .. }
            | Action::InsertRows { .. }
            | Action::RemoveRows { .. }
            | Action::InsertCols { .. }
            | Action::RemoveCols { .. }
            | Action::Batch(_) => {}
        }
    }

    /// Whether every sheet `action` names exists, so applying it cannot fail partway.
    fn addressable(&self, action: &Action) -> bool {
        match action {
            Action::SetCell { sheet, .. }
            | Action::SetFormula { sheet, .. }
            | Action::SetFormat { sheet, .. }
            | Action::SetKind { sheet, .. }
            | Action::SetStyle { sheet, .. }
            | Action::SetColWidth { sheet, .. }
            | Action::SetRowHeight { sheet, .. }
            | Action::SetColHidden { sheet, .. }
            | Action::SetRowHidden { sheet, .. }
            | Action::SetFilter { sheet, .. }
            | Action::SetMerge { sheet, .. }
            | Action::SetMatrix { sheet, .. }
            | Action::SetCheckbox { sheet, .. }
            | Action::SetComment { sheet, .. }
            | Action::SetLinks { sheet, .. }
            | Action::SetRules { sheet, .. }
            | Action::SetBars { sheet, .. }
            | Action::SetValidations { sheet, .. }
            | Action::InsertRows { sheet, .. }
            | Action::RemoveRows { sheet, .. }
            | Action::InsertCols { sheet, .. }
            | Action::RemoveCols { sheet, .. }
            | Action::SetPrint { sheet, .. }
            | Action::SetFrozen { sheet, .. } => self.sheet(*sheet).is_some(),
            // Names and the locale are document-level, so there is no sheet index to be wrong
            // about.
            Action::SetName { .. } | Action::SetLocale { .. } | Action::SetMeta { .. } => true,
            // One past the end is where a sheet is appended, so an insert is checked with
            // `<=` and a removal with `<`.
            Action::InsertSheet { index, .. } => *index <= self.sheets.len(),
            Action::RemoveSheet { index } => *index < self.sheets.len(),
            Action::MoveSheet { from, to } => *from.max(to) < self.sheets.len(),
            Action::RenameSheet { index, .. } | Action::SetSheetHidden { index, .. } => {
                self.sheet(*index).is_some()
            }
            Action::InsertChart { sheet, index, .. } => self
                .sheet(*sheet)
                .is_some_and(|s| *index <= s.charts().len()),
            Action::RemoveChart { sheet, index }
            | Action::ReshapeChart { sheet, index, .. }
            | Action::ReplaceChart { sheet, index, .. } => self
                .sheet(*sheet)
                .is_some_and(|s| *index < s.charts().len()),
            Action::Batch(actions) => actions.iter().all(|a| self.addressable(a)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(row: u32, value: f64) -> Action {
        Action::SetCell {
            sheet: 0,
            pos: Pos::new(row, 0),
            value: CellValue::Number(value),
        }
    }

    /// Two writes to the same cell in one batch: only undoing them in reverse order restores the
    /// original.
    #[test]
    fn a_batch_undoes_in_the_opposite_order() {
        let mut doc = Document::default();
        let inverse = doc
            .apply(Action::Batch(vec![set(0, 1.0), set(0, 2.0), set(1, 9.0)]))
            .unwrap();
        assert_eq!(
            doc.sheet(0).unwrap().get(Pos::new(0, 0)),
            CellValue::Number(2.0)
        );

        assert!(doc.apply(inverse).is_some());
        assert_eq!(doc.sheet(0).unwrap().get(Pos::new(0, 0)), CellValue::Empty);
        assert_eq!(doc.sheet(0).unwrap().get(Pos::new(1, 0)), CellValue::Empty);
    }

    /// A batch that cannot be applied in full is not applied at all.
    #[test]
    fn a_batch_naming_a_missing_sheet_writes_nothing() {
        let mut doc = Document::default();
        let bad = Action::SetCell {
            sheet: 7,
            pos: Pos::new(0, 0),
            value: CellValue::Number(1.0),
        };
        assert!(doc.apply(Action::Batch(vec![set(0, 1.0), bad])).is_none());
        assert_eq!(
            doc.sheet(0).unwrap().get(Pos::new(0, 0)),
            CellValue::Empty,
            "the first action must not have landed"
        );
    }

    /// A batch is applied or refused before any of it lands, whichever index is wrong.
    #[test]
    fn a_batch_reaching_past_the_last_sheet_or_chart_writes_nothing() {
        let chart = || {
            let app = crate::App::new();
            let spec = crate::ChartSpec {
                series: vec![("A1:A2".to_owned(), None)],
                ..crate::ChartSpec::new(crate::ChartKind::Pie)
            };
            app.add_chart(0, &spec, "0mm", "0mm", "60mm", "40mm")
                .unwrap();
            Box::new(app.charts(0).unwrap().remove(0))
        };
        let doc = || {
            let mut doc = Document::default();
            let sheet = Box::new(Sheet::new("Second"));
            doc.apply(Action::InsertSheet { index: 1, sheet }).unwrap();
            let chart = chart();
            doc.apply(Action::InsertChart {
                sheet: 0,
                index: 0,
                chart,
            })
            .unwrap();
            doc
        };
        let lands = |action: Action| {
            let mut doc = doc();
            let done = doc
                .apply(Action::Batch(vec![set(0, 1.0), action]))
                .is_some();
            let landed = !doc.sheet(0).unwrap().get(Pos::new(0, 0)).is_empty()
                || !doc.sheet(1).unwrap().get(Pos::new(0, 0)).is_empty();
            assert_eq!(done, landed, "in full or not at all");
            done
        };
        for (from, to, may) in [(0, 1, true), (1, 0, true), (0, 2, false), (2, 0, false)] {
            assert_eq!(lands(Action::MoveSheet { from, to }), may, "{from} to {to}");
            assert_eq!(
                doc().apply(Action::MoveSheet { from, to }).is_some(),
                may,
                "{from} to {to} on its own"
            );
        }
        for (index, may) in [(1, true), (2, false)] {
            let insert = || Action::InsertChart {
                sheet: 0,
                index,
                chart: chart(),
            };
            assert_eq!(lands(insert()), may, "a chart at {index}");
            assert_eq!(doc().apply(insert()).is_some(), may, "a chart at {index}");
        }
        assert!(lands(Action::RemoveChart { sheet: 0, index: 0 }));
        assert!(!lands(Action::RemoveChart { sheet: 0, index: 1 }));
        let mut one = doc();
        let past = Action::RemoveSheet { index: 2 };
        assert!(one.apply(Action::Batch(vec![set(0, 1.0), past])).is_none());
        assert!(one.sheet(0).unwrap().get(Pos::new(0, 0)).is_empty());
    }

    /// A batch is called after the part that matters most in it.
    #[test]
    fn a_batch_is_named_for_its_heaviest_part() {
        let format = || Action::SetFormat {
            sheet: 0,
            pos: Pos::new(0, 0),
            format: None,
        };
        let height = || Action::SetRowHeight {
            sheet: 0,
            row: 0,
            height: None,
            measured: false,
        };
        let insert = || Action::InsertRows {
            sheet: 0,
            at: 0,
            count: 1,
            kinds: Vec::new(),
        };
        let both = || Action::Batch(vec![set(0, 1.0), format()]);
        for (parts, name) in [
            (vec![set(0, 1.0), set(0, 2.0)], "Typing in A1"),
            (vec![format(), format()], "Formatting of A1"),
            (vec![set(0, 1.0), format()], "Changes of A1"),
            (vec![height(), set(0, 1.0)], "Resize row 1"),
            (vec![insert(), set(0, 1.0)], "Insert row 1"),
            (vec![insert(), format()], "Insert row 1"),
            (vec![insert(), both()], "Insert row 1"),
            (vec![both(), format()], "Changes of A1"),
        ] {
            assert_eq!(Action::Batch(parts).name(false), name);
        }
    }

    /// Whether a height is a measure of the row's content goes with it, back and forth.
    #[test]
    fn a_measured_height_is_still_one_after_undo() {
        let mut doc = Document::default();
        let height = |measured, mm: &str| Action::SetRowHeight {
            sheet: 0,
            row: 3,
            height: Some(mm.to_owned()),
            measured,
        };
        doc.apply(height(true, "9mm")).unwrap();
        assert!(doc.sheet(0).unwrap().row_measured(3));
        let back = doc.apply(height(false, "7mm")).unwrap();
        assert!(!doc.sheet(0).unwrap().row_measured(3));
        doc.apply(back).unwrap();
        assert!(doc.sheet(0).unwrap().row_measured(3));
        assert_eq!(doc.sheet(0).unwrap().row_height(3), Some("9mm"));
    }

    /// Undoing a row insertion scrolls to the rows, not back to column A.
    #[test]
    fn a_footprint_is_revealed_without_losing_the_other_axis() {
        let rows = Action::RemoveRows {
            sheet: 0,
            at: 40,
            count: 2,
        }
        .footprint()
        .unwrap();
        assert_eq!(rows.reveal(Pos::new(3, 30)), Some(Pos::new(40, 30)));
        let cols = Action::RemoveCols {
            sheet: 0,
            at: 7,
            count: 1,
        }
        .footprint()
        .unwrap();
        assert_eq!(cols.reveal(Pos::new(90, 2)), Some(Pos::new(90, 7)));
        assert_eq!(
            (rows.start, rows.end),
            (Pos::new(40, 0), Pos::new(41, crate::MAX_COLS - 1))
        );
        assert_eq!(
            (cols.start, cols.end),
            (Pos::new(0, 7), Pos::new(crate::MAX_ROWS - 1, 7))
        );
        // Cells that start in row 1 are not whole columns.
        let cells = Action::Batch(vec![set(0, 1.0), set(5, 1.0)])
            .footprint()
            .unwrap();
        assert_eq!(cells.reveal(Pos::new(90, 2)), Some(Pos::new(0, 0)));
        let batch = Action::Batch(vec![set(5, 1.0), set(2, 1.0)])
            .footprint()
            .unwrap();
        assert_eq!((batch.start, batch.end), (Pos::new(2, 0), Pos::new(5, 0)));
        assert_eq!(batch.reveal(Pos::new(50, 50)), Some(Pos::new(2, 0)));
        assert_eq!(
            batch.reveal(Pos::new(4, 0)),
            None,
            "the cursor is in it already"
        );
    }
}
