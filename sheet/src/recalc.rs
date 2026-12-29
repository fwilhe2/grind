// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Calculating a document: every formula, or after an edit only what depends on it
//! (`doc/speed.md`).
//!
//! A whole calculation leaves the document [`Settled`]: every formula cell holds what it computes.
//! From then on [`crate::Document::apply`] notes the cells it writes, and the next calculation
//! takes those, the formulas that read them, directly or through others, and the ones that depend
//! on more than cells ([`graph::Read::always`]). Any other change that can move a result ends it,
//! and everything is calculated again. In doubt a formula is calculated: a wrong value is far
//! worse than a slow one.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use crate::action::Action;
use crate::formula::eval::{Address, Area, Engine, TURN_MS, from_cell, to_cell};
use crate::formula::value::Value;
use crate::model::{CellValue, Document, Pos, Span};
use crate::{MAX_ROWS, graph, is_error};

/// How many cells the array formulas of a document may fill when it is calculated: twice a whole
/// column.
const MAX_ARRAY_ELEMENTS: u64 = 2 * MAX_ROWS as u64;

/// How often the formulas are gone through for what depends on an edit. Each pass follows any
/// chain running down the sheet, or on every other pass up it, so only one that keeps turning
/// needs many.
const MAX_PASSES: usize = 16;

/// How many cells the formulas an edit touches may read and still be calculated inside the edit
/// where the shell asked to wait for nothing ([`crate::App::defer_recalc`]): a few milliseconds.
const LIGHT: u64 = 1 << 17;

/// That every formula cell holds what it computes, but for what depends on the cells written
/// since.
#[derive(Clone, Debug, Default)]
pub(crate) struct Settled {
    /// What a formula came to, where its cell holds that differently: an error is stored as text,
    /// and a value the file rounded stays as it was.
    kept: HashMap<Address, Value>,
    /// The cells written since.
    changed: BTreeSet<Address>,
    /// Those of them whose formula is another now.
    rewritten: BTreeSet<Address>,
    /// What each formula reads, once an edit has asked.
    reads: Option<Reads>,
    /// Whether `reads` takes in everything written.
    fresh: bool,
}

/// What the formulas of a document read, without a reverse index: going through 50,000 of them
/// takes a fraction of a millisecond, and keeping them right takes no more than the cell edited.
#[derive(Clone, Debug, Default)]
struct Reads {
    /// Every area a formula reads, with its cell, in the order of the cells.
    each: Vec<(Area, Address)>,
    always: BTreeSet<Address>,
    open: BTreeSet<Address>,
    /// How far each sheet went when `open` was read.
    extents: Vec<(u32, u32)>,
}

impl Reads {
    /// `rest` is awaited after each formula.
    async fn of(doc: &Document, mut rest: impl AsyncFnMut()) -> Self {
        let mut reads = Self {
            extents: extents(doc),
            ..Self::default()
        };
        let engine = Engine::new(doc);
        for (sheet, cells) in doc.sheets.iter().enumerate() {
            for (pos, formula) in cells.formulas() {
                reads.add(doc, &engine, Address::new(sheet, pos), formula);
                rest().await;
            }
        }
        reads
    }

    fn add<'d>(&mut self, doc: &'d Document, engine: &Engine<'d>, at: Address, formula: &str) {
        let read = graph::read(doc, engine, at, formula);
        self.each
            .extend(read.areas.into_iter().map(|area| (area, at)));
        if read.always {
            self.always.insert(at);
        }
        if read.open {
            self.open.insert(at);
        }
    }

    /// Read the formulas in `cells` again.
    fn again(&mut self, doc: &Document, cells: &BTreeSet<Address>) {
        self.each.retain(|(_, by)| !cells.contains(by));
        self.always.retain(|at| !cells.contains(at));
        self.open.retain(|at| !cells.contains(at));
        let engine = Engine::new(doc);
        for &at in cells {
            if let Some(formula) = doc.sheet(at.sheet).and_then(|s| s.formula(at.pos)) {
                self.add(doc, &engine, at, formula);
            }
        }
        self.each.sort_by_key(|(_, by)| *by);
    }

    /// How many cells holding something the formulas in `cells` read.
    fn weight(&self, cells: &BTreeSet<Address>, doc: &Document) -> u64 {
        let extents = extents(doc);
        let held = |area: &Area| {
            let (rows, cols) = extents.get(area.sheet).copied().unwrap_or_default();
            let rows = area.rows.end.min(rows).saturating_sub(area.rows.start);
            let cols = area.cols.end.min(cols).saturating_sub(area.cols.start);
            1 + u64::from(rows) * u64::from(cols)
        };
        (cells.iter())
            .flat_map(|at| {
                let from = self.each.partition_point(|(_, by)| by < at);
                self.each[from..].iter().take_while(move |(_, by)| by == at)
            })
            .map(|(area, _)| held(area))
            .sum()
    }
}

fn extents(doc: &Document) -> Vec<(u32, u32)> {
    doc.sheets.iter().map(crate::Sheet::cell_extent).collect()
}

/// The cells whose value may be another one, for asking whether an area holds any.
#[derive(Default)]
struct Moved {
    /// The rows, by sheet and column.
    rows: BTreeMap<(usize, u32), BTreeSet<u32>>,
    /// The smallest rectangle around them on each sheet, which most formulas are outside of.
    around: BTreeMap<usize, Area>,
}

impl Moved {
    fn add(&mut self, at: Address) {
        let Pos { row, col } = at.pos;
        self.rows.entry((at.sheet, col)).or_default().insert(row);
        let around = self.around.entry(at.sheet).or_insert_with(|| Area::of(at));
        around.rows = around.rows.start.min(row)..around.rows.end.max(row + 1);
        around.cols = around.cols.start.min(col)..around.cols.end.max(col + 1);
    }

    fn meets(&self, area: &Area) -> bool {
        self.around.get(&area.sheet).is_some_and(|around| {
            area.rows.start < around.rows.end
                && around.rows.start < area.rows.end
                && area.cols.start < around.cols.end
                && around.cols.start < area.cols.end
        }) && !area.cols.is_empty()
            && !area.rows.is_empty()
            && (self.rows)
                .range((area.sheet, area.cols.start)..(area.sheet, area.cols.end))
                .any(|(_, rows)| rows.range(area.rows.clone()).next().is_some())
    }
}

/// What an edit leaves to calculate: the formula cells, an array formula by its first.
pub(crate) struct Due(BTreeSet<Address>);

impl Due {
    fn add(&mut self, doc: &Document, at: Address, moved: &mut Moved) {
        if !self.0.insert(at) {
            return;
        }
        match array(doc, at) {
            Some(span) => elements(at, span).for_each(|at| moved.add(at)),
            None => moved.add(at),
        }
    }

    /// Whether calculating it is quick enough to wait for.
    pub(crate) fn light(&self, settled: &Settled, doc: &Document) -> bool {
        let weight = |reads: &Reads| reads.weight(&self.0, doc);
        (settled.reads.as_ref()).is_some_and(|reads| weight(reads) <= LIGHT)
    }
}

impl Settled {
    /// `action` is about to be applied to `doc`: whether the document is still settled after it.
    pub(crate) fn outlives(&mut self, action: &Action, doc: &Document) -> bool {
        match action {
            Action::SetCell { sheet, pos, .. } => self.wrote(Address::new(*sheet, *pos)),
            Action::SetFormula {
                sheet,
                pos,
                formula,
                ..
            } => {
                let at = Address::new(*sheet, *pos);
                let held = doc.sheet(*sheet).and_then(|s| s.formula(*pos));
                if held != formula.as_deref() {
                    self.rewritten.insert(at);
                }
                self.wrote(at);
            }
            // A hidden row counts for `SUBTOTAL` and `AGGREGATE` alone, which are always due.
            Action::SetFilter { .. }
            | Action::SetRowHidden { .. }
            | Action::SetFormat { .. }
            | Action::SetKind { .. }
            | Action::SetStyle { .. }
            | Action::SetColWidth { .. }
            | Action::SetRowHeight { .. }
            | Action::SetColHidden { .. }
            | Action::SetMerge { .. }
            | Action::SetCheckbox { .. }
            | Action::SetComment { .. }
            | Action::SetLinks { .. }
            | Action::SetValidations { .. }
            | Action::SetRules { .. }
            | Action::SetMeta { .. }
            | Action::SetSheetHidden { .. }
            | Action::SetFrozen { .. }
            | Action::SetPrint { .. }
            | Action::InsertChart { .. }
            | Action::RemoveChart { .. }
            | Action::ReshapeChart { .. }
            | Action::ReplaceChart { .. }
            // Its parts are applied one by one.
            | Action::Batch(_) => {}
            Action::SetMatrix { .. }
            | Action::SetName { .. }
            | Action::SetLocale { .. }
            | Action::InsertSheet { .. }
            | Action::RemoveSheet { .. }
            | Action::MoveSheet { .. }
            | Action::RenameSheet { .. }
            | Action::InsertRows { .. }
            | Action::RemoveRows { .. }
            | Action::InsertCols { .. }
            | Action::RemoveCols { .. } => return false,
        }
        true
    }

    fn wrote(&mut self, at: Address) {
        self.kept.remove(&at);
        self.changed.insert(at);
        self.fresh = false;
    }

    /// Take in what the formulas of `doc` read now, which [`Settled::due`] goes by.
    pub(crate) fn refresh(&mut self, doc: &Document) {
        let Some(reads) = self.reads.as_mut() else {
            let reads = at_once(Reads::of(doc, async || {}));
            // How far the sheets went before is not known.
            self.changed.extend(&reads.open);
            self.reads = Some(reads);
            self.rewritten.clear();
            self.fresh = true;
            return;
        };
        if self.fresh {
            return;
        }
        let mut again = std::mem::take(&mut self.rewritten);
        // The sheet going further or less far moves every whole row and column.
        let open = |reads: &Reads| !reads.open.is_empty();
        if open(reads) || !again.is_empty() {
            let extents = extents(doc);
            if extents != reads.extents {
                again.extend(&reads.open);
                self.changed.extend(&reads.open);
                reads.extents = extents;
            }
        }
        if !again.is_empty() {
            reads.again(doc, &again);
        }
        self.fresh = true;
    }

    /// The formula cells that may come to something else now, or `None` where that is not known.
    pub(crate) fn due(&self, doc: &Document) -> Option<Due> {
        self.due_with(doc, None)
    }

    /// [`Settled::due`] once the cell at `more` changes too.
    fn due_with(&self, doc: &Document, more: Option<Address>) -> Option<Due> {
        let reads = self.reads.as_ref().filter(|_| self.fresh)?;
        let (mut due, mut moved) = (Due(BTreeSet::new()), Moved::default());
        for &at in self.changed.iter().chain(&more) {
            let sheet = doc.sheet(at.sheet)?;
            let anchor = sheet.matrix_at(at.pos).map_or(at.pos, |(anchor, _)| anchor);
            if sheet.formula(anchor).is_some() {
                due.add(doc, Address::new(at.sheet, anchor), &mut moved);
            }
            moved.add(at);
        }
        for &at in &reads.always {
            due.add(doc, at, &mut moved);
        }
        for pass in 0..MAX_PASSES {
            let before = due.0.len();
            let mut visit = |(area, by): &(Area, Address)| {
                if moved.meets(area) {
                    due.add(doc, *by, &mut moved);
                }
            };
            if pass % 2 == 0 {
                reads.each.iter().for_each(&mut visit);
            } else {
                reads.each.iter().rev().for_each(&mut visit);
            }
            if due.0.len() == before {
                return Some(due);
            }
        }
        None
    }
}

/// What `formula`, about to go into `at`, comes to there, without calculating what stands;
/// `None` where nothing is known to.
pub(crate) fn preview(doc: &mut Document, at: Address, formula: &str) -> Option<CellValue> {
    let mut settled = doc.edits.settled.take()?;
    settled.refresh(doc);
    let value = settled.due_with(doc, Some(at)).map(|due| {
        let mut due: HashSet<Address> = cells(doc, Some(&due)).0.into_iter().collect();
        // A formula reading its own cell is a circle.
        due.insert(at);
        to_cell(Engine::over_standing(doc, &due, &settled.kept).eval(formula, at))
    });
    doc.edits.settled = Some(settled);
    value
}

/// The rectangle an array formula held in `at` fills.
fn array(doc: &Document, at: Address) -> Option<Span> {
    let (anchor, span) = doc.sheet(at.sheet)?.matrix_at(at.pos)?;
    (anchor == at.pos).then_some(span)
}

fn elements(at: Address, span: Span) -> impl Iterator<Item = Address> {
    let (start, end) = (at.pos, span.end(at.pos));
    (start.row..=end.row).flat_map(move |row| {
        (start.col..=end.col).map(move |col| Address::new(at.sheet, Pos::new(row, col)))
    })
}

/// The cells to calculate, all or those `due`, in the order that decides what a circle comes to:
/// sheet by sheet, the formulas and then the other cells of the array formulas. `false` when some
/// were left out: a file may span one array formula over a whole sheet, and past
/// [`MAX_ARRAY_ELEMENTS`] in all an array's first cell is calculated and the others keep what they
/// hold.
fn cells(doc: &Document, due: Option<&Due>) -> (Vec<Address>, bool) {
    let mut left = MAX_ARRAY_ELEMENTS;
    let mut whole = true;
    let mut out = Vec::new();
    for (index, sheet) in doc.sheets.iter().enumerate() {
        let is_due = |at: &Address| due.is_none_or(|due| due.0.contains(at));
        match due {
            None => out.extend(sheet.formulas().map(|(pos, _)| Address::new(index, pos))),
            Some(due) => {
                let first = Address::new(index, Pos::new(0, 0));
                out.extend(due.0.range(first..).take_while(|at| at.sheet == index));
            }
        }
        for (anchor, span) in sheet.matrices() {
            let at = Address::new(index, anchor);
            if !is_due(&at) {
                continue;
            }
            match left.checked_sub(u64::from(span.rows) * u64::from(span.cols)) {
                Some(rest) => {
                    left = rest;
                    out.extend(elements(at, span).filter(|element| *element != at));
                }
                None => whole = false,
            }
        }
    }
    (out, whole)
}

/// A formula cell that computes something else than it holds.
pub(crate) struct Difference {
    pub sheet: usize,
    pub pos: Pos,
    pub value: CellValue,
    /// Whether a good value becomes an error ([`crate::Recalc::spoiled`]).
    pub error: bool,
}

/// What calculating came to.
pub(crate) struct Calculated {
    pub differences: Vec<Difference>,
    /// [`Settled::kept`] of the cells calculated.
    kept: Vec<(Address, Value)>,
    /// The cells calculated, unless it was all of them.
    only: Option<HashSet<Address>>,
    whole: bool,
    /// [`Settled::reads`], where every cell was calculated and the next edit should find it.
    reads: Option<Reads>,
}

impl Calculated {
    /// Read what every formula reads too, so that the next edit need not.
    pub(crate) fn reading(mut self, doc: &Document) -> Self {
        if self.only.is_none() {
            self.reads = Some(at_once(Reads::of(doc, async || {})));
        }
        self
    }

    /// [`Calculated::reading`] for a thread that has more to do.
    pub(crate) async fn reading_in_turns(
        mut self,
        doc: &Document,
        now: &dyn Fn() -> f64,
        pause: &mut impl AsyncFnMut(),
    ) -> Self {
        if self.only.is_none() {
            let (mut since, mut read) = (now(), 0_usize);
            let rest = async || {
                read += 1;
                if read.is_multiple_of(64) && now() - since >= TURN_MS {
                    pause().await;
                    since = now();
                }
            };
            self.reads = Some(Reads::of(doc, rest).await);
        }
        self
    }

    /// The cells whose good value would become an error.
    pub(crate) fn errors(&self) -> Vec<(usize, Pos)> {
        (self.differences.iter())
            .filter(|cell| cell.error)
            .map(|cell| (cell.sheet, cell.pos))
            .collect()
    }

    /// Store the results in `doc`, the document they were calculated from, which is settled then;
    /// `before` is what it was, for the cells not calculated. The way back, if anything changed.
    pub(crate) fn store(self, doc: &mut Document, before: Option<Settled>) -> Option<Action> {
        let updates: Vec<Action> = (self.differences.into_iter())
            .map(
                |Difference {
                     sheet, pos, value, ..
                 }| Action::SetCell { sheet, pos, value },
            )
            .collect();
        doc.edits.settled = None;
        let inverse = (!updates.is_empty()).then(|| {
            doc.apply(Action::Batch(updates))
                .expect("every sheet index came from the document itself")
        });
        let mut settled = match (self.only, before) {
            (Some(only), Some(mut settled)) => {
                for at in &only {
                    settled.kept.remove(at);
                }
                settled.changed.clear();
                settled
            }
            _ => Settled {
                fresh: self.reads.is_some(),
                reads: self.reads,
                ..Settled::default()
            },
        };
        settled.kept.extend(self.kept);
        doc.edits.settled = self.whole.then(|| Box::new(settled));
        debug_assert_eq!(missed(doc), None, "an edit's recalculation left it");
        inverse
    }
}

/// Every formula cell whose computed value differs from its stored one: of all of them, or of
/// those `due` in a document otherwise [`Settled`]. `progress` gets `(formulas done, formulas in
/// all)`. Shared by recalculation and [`crate::lint::STALE_VALUE`], so the two cannot disagree.
pub(crate) fn calculate(
    doc: &Document,
    due: Option<(&Settled, &Due)>,
    progress: impl FnMut(usize, usize),
) -> Calculated {
    at_once(calculate_with(doc, due, None, progress, async |_, _| {}))
}

/// [`calculate`] for a thread that has more to do: every [`TURN_MS`] by `now`, `pause` is awaited
/// with what `progress` gets.
pub(crate) async fn calculate_in_turns(
    doc: &Document,
    due: Option<(&Settled, &Due)>,
    now: &dyn Fn() -> f64,
    pause: impl AsyncFnMut(usize, usize),
) -> Calculated {
    calculate_with(doc, due, Some(now), |_, _| {}, pause).await
}

/// What `work` comes to, which waits for nothing.
fn at_once<T>(work: impl Future<Output = T>) -> T {
    match pin!(work).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(done) => done,
        Poll::Pending => unreachable!("only a pause waits"),
    }
}

async fn calculate_with(
    doc: &Document,
    due: Option<(&Settled, &Due)>,
    now: Option<&dyn Fn() -> f64>,
    mut progress: impl FnMut(usize, usize),
    mut pause: impl AsyncFnMut(usize, usize),
) -> Calculated {
    let (cells, whole) = cells(doc, due.map(|(_, due)| due));
    let only: Option<HashSet<Address>> = due.map(|_| cells.iter().copied().collect());
    // The engine memoises per cell, so this is one pass whatever the dependency order.
    let mut engine = match (due, &only) {
        (Some((settled, _)), Some(only)) => Engine::over_standing(doc, only, &settled.kept),
        _ => Engine::new(doc),
    };
    if let Some(now) = now {
        engine.in_turns(now);
    }
    let (mut differences, mut kept) = (Vec::new(), Vec::new());
    for (done, &at) in (1..).zip(&cells) {
        if done % 2048 == 0 {
            progress(done, cells.len());
        }
        let mut came_to = engine.value(at);
        while engine.stopped() {
            pause(done, cells.len()).await;
            engine.go_on();
            came_to = engine.value(at);
        }
        let value = to_cell(came_to.clone());
        let previous = doc.sheets[at.sheet].get(at.pos);
        let differs = !same_value(&value, &previous);
        let holds = if differs { &value } else { &previous };
        if !identical(&came_to, holds) {
            kept.push((at, came_to));
        }
        if differs {
            differences.push(Difference {
                sheet: at.sheet,
                pos: at.pos,
                error: is_error(&value) && !is_error(&previous) && !previous.is_empty(),
                value,
            });
        }
    }
    drop(engine);
    Calculated {
        differences,
        kept,
        only,
        whole,
        reads: None,
    }
}

/// A cell a whole calculation would still change, in a document said to be settled that is small
/// enough to ask. None of the clock's or of chance's, which changes by itself.
fn missed(doc: &Document) -> Option<Address> {
    let formulas: usize = doc.sheets.iter().map(crate::Sheet::formula_count).sum();
    let moving = |text: &str| {
        let text = text.to_ascii_uppercase();
        ["NOW", "TODAY", "RAND"]
            .iter()
            .any(|name| text.contains(name))
    };
    let texts = doc
        .sheets
        .iter()
        .flat_map(|sheet| sheet.formulas().map(|(_, text)| text));
    if doc.edits.settled.is_none()
        || formulas > 200
        || (texts.chain(doc.names.values().map(String::as_str))).any(moving)
    {
        return None;
    }
    let done = calculate(doc, None, |_, _| {});
    (done.differences.first()).map(|cell| Address::new(cell.sheet, cell.pos))
}

/// Whether a formula's computed value is what its cache holds: equal, or numbers equal to the ten
/// significant digits a cache may be written to — a spreadsheet service exports `0.3333333333`
/// for a third, and that is not a stale value.
fn same_value(computed: &CellValue, cached: &CellValue) -> bool {
    match (computed, cached) {
        (CellValue::Number(a), CellValue::Number(b)) => {
            a == b || (a - b).abs() <= 5e-10 * a.abs().max(b.abs())
        }
        _ => computed == cached,
    }
}

/// Whether a formula reading `cell` gets `value` to the last bit.
fn identical(value: &Value, cell: &CellValue) -> bool {
    match (value, cell) {
        (Value::Number(a), CellValue::Number(b)) => a.to_bits() == b.to_bits(),
        _ => *value == from_cell(cell.clone()),
    }
}

/// `doc` as far as a calculation reads it.
fn formulas_of(doc: &Document) -> Document {
    Document {
        sheets: doc.sheets.clone(),
        names: doc.names.clone(),
        null_date: doc.null_date,
        null_year: doc.null_year,
        locale: doc.locale.clone(),
        ..Document::default()
    }
}

/// [`formulas_of`], settled as `doc` is: to calculate from while `doc` is still used.
pub(crate) fn snapshot(doc: &Document) -> Document {
    let mut copy = formulas_of(doc);
    copy.edits.settled.clone_from(&doc.edits.settled);
    copy
}

/// How many of `errors`, cells whose good value would become an error, hold a value from a program
/// that knows more: before the edit `undone` takes back they had one too, and this build made an
/// error of it. The rest are the edit's own doing, as `=1/[.A1]` is once 0 is typed into A1.
pub(crate) fn beyond_this_build<'a>(
    doc: &Document,
    undone: impl IntoIterator<Item = &'a Action>,
    errors: &[(usize, Pos)],
) -> usize {
    if errors.is_empty() {
        return 0;
    }
    let mut before = formulas_of(doc);
    let mut cells: Vec<(usize, Option<Pos>)> = (errors.iter())
        .map(|(sheet, pos)| (*sheet, Some(*pos)))
        .collect();
    for action in undone {
        if before.apply(action.clone()).is_none() {
            return errors.len();
        }
        for (sheet, pos) in &mut cells {
            *pos = pos.and_then(|pos| action.carries(*sheet, pos));
        }
    }
    let mut engine = Engine::new(&before);
    let mut fails = |sheet: usize, pos: Pos| {
        let at = Address::new(sheet, pos);
        let held = before.sheets.get(sheet).map(|s| s.get(pos));
        held.is_some_and(|value| !is_error(&value)) && is_error(&to_cell(engine.value(at)))
    };
    (cells.into_iter())
        .filter(|(sheet, pos)| pos.is_some_and(|pos| fails(*sheet, pos)))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, RecalcMode};

    const EDITS: RecalcMode = RecalcMode::Document;

    fn sheet(cells: &[(&str, &str)]) -> App {
        let app = App::new();
        for (at, text) in cells {
            enter(&app, at, text);
        }
        app
    }

    fn enter(app: &App, at: &str, text: &str) {
        let pos = crate::a1::parse(at).unwrap().start;
        let pos = Pos::new(pos.row.unwrap().index, pos.col.unwrap().index);
        app.enter(0, pos, text, EDITS).unwrap();
    }

    /// The formula cells an edit of `at` leaves to calculate.
    fn due(app: &App, at: &str, text: &str) -> usize {
        let pos = crate::a1::parse(at).unwrap().start;
        let pos = Pos::new(pos.row.unwrap().index, pos.col.unwrap().index);
        app.enter(0, pos, text, RecalcMode::No).unwrap();
        let mut state = app.state.write().unwrap();
        let mut settled = state
            .doc
            .edits
            .settled
            .take()
            .expect("settled before the edit");
        settled.refresh(&state.doc);
        settled.due(&state.doc).expect("known").0.len()
    }

    #[test]
    fn an_edit_calculates_what_reads_it_and_no_more() {
        let cells = [
            ("A1", "1"),
            ("B1", "=[.A1]+1"),
            ("C1", "=[.B1]*2"),
            ("A2", "2"),
            ("B2", "=[.A2]+1"),
            ("D9", "=SUM([.C1:.C5])"),
        ];
        assert_eq!(due(&sheet(&cells), "A1", "5"), 3);
        assert_eq!(due(&sheet(&cells), "A2", "5"), 1);
        assert_eq!(due(&sheet(&cells), "F7", "5"), 0);
        assert_eq!(due(&sheet(&cells), "C1", "5"), 1);
        assert_eq!(due(&sheet(&cells), "B2", "=[.C1]"), 1);
    }

    /// Every cell a formula reads is one [`graph::read`] names, or it is always calculated.
    #[track_caller]
    fn read_as_named(doc: &Document, from: &str) -> usize {
        let mut checked = 0;
        let engine = Engine::new(doc);
        for (sheet, cells) in doc.sheets.iter().enumerate() {
            for (pos, formula) in cells.formulas() {
                let at = Address::new(sheet, pos);
                let read = graph::read(doc, &engine, at, formula);
                if read.always {
                    continue;
                }
                checked += 1;
                let mut evaluating = Engine::over_cached(doc);
                if cells.matrix_at(pos).is_some() {
                    if let Ok(expr) = crate::formula::parse::parse(formula) {
                        evaluating.matrix(&expr, at);
                    }
                } else {
                    evaluating.eval(formula, at);
                }
                for cell in evaluating.log.take() {
                    assert!(
                        read.areas.iter().any(|area| area.holds(cell)),
                        "{from}: {formula} in {at:?} read {cell:?}"
                    );
                }
            }
        }
        checked
    }

    fn documents(folder: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                documents(&path, out);
            } else if (path.extension()).is_some_and(|e| ["ods", "fods"].iter().any(|k| e == *k)) {
                out.push(path);
            }
        }
    }

    /// Over the documents of the tests, the function samples among them, and LibreOffice's.
    #[test]
    fn every_cell_an_evaluation_reads_is_one_the_formula_names() {
        let mut files = Vec::new();
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        documents(&here.join("tests"), &mut files);
        if let Some(corpus) = std::env::var_os("GRIND_LO_CORPUS") {
            documents(&std::path::Path::new(&corpus).join("sc/qa"), &mut files);
        }
        let mut checked = 0;
        for file in files {
            let app = App::new();
            if app.open_file(&file).is_ok() {
                let state = app.state.read().unwrap();
                checked += read_as_named(&state.doc, &file.display().to_string());
            }
        }
        assert!(checked > 500, "{checked}");
    }

    #[test]
    fn formulas_reading_past_what_they_name_are_always_calculated() {
        for formula in [
            "=SUMIF([.A1:.A3];1;[.B1])",
            "=AVERAGEIF([.A1:.A3];1;[.B1:.B2])",
            "=SUM([.A1]:INDEX([.C1:.C3];2))",
            "=INDIRECT(\"A1\")",
            "=OFFSET([.A1];1;1)",
            "=SUBTOTAL(9;[.A1:.A3])",
            "=NOW()",
        ] {
            let doc = Document::default();
            let at = Address::new(0, Pos::new(5, 5));
            assert!(
                graph::read(&doc, &Engine::new(&doc), at, formula).always,
                "{formula}"
            );
        }
        let doc = Document::default();
        let at = Address::new(0, Pos::new(5, 5));
        let read = graph::read(
            &doc,
            &Engine::new(&doc),
            at,
            "=SUMIF([.A1:.A3];1;[.B1:.B3])",
        );
        assert!(!read.always);
    }

    /// Typed where nothing recalculates, a formula shows what a whole calculation says.
    #[test]
    fn a_formula_typed_comes_to_what_it_does_anywhere() {
        let cells = [("A1", "5"), ("B1", "=[.A1]+1"), ("C1", "=[.B1]*2")];
        for formula in ["=[.C1]", "=SUM([.A:.C])", "=[.B1]+[.A1]", "=1/0"] {
            for col in 0..5 {
                let [settled, fresh] = [true, false].map(|settled| {
                    let app = sheet(&cells);
                    if !settled {
                        app.state.write().unwrap().doc.edits.settled = None;
                    }
                    let at = Pos::new(0, col);
                    app.enter(0, at, formula, RecalcMode::No).unwrap();
                    app.state.read().unwrap().doc.sheets[0].get(at)
                });
                assert_eq!(settled, fresh, "{formula} in column {col}");
            }
        }
    }

    #[test]
    fn a_shell_that_waits_for_nothing_owes_only_what_is_long() {
        let app = sheet(&[("A1", "1"), ("B1", "=[.A1]+1")]);
        app.defer_recalc(true);
        enter(&app, "A1", "2");
        assert!(!app.take_recalc_owed());
        assert_eq!(
            app.get_viewport(0, 0..1, 1..2).unwrap().text(0, 1),
            Some("3")
        );
        // Whether the rest is right is not known once a name moved.
        app.set_name("n", "1").unwrap();
        enter(&app, "A1", "5");
        assert!(app.take_recalc_owed());
        app.recalc_in_place(true, false, |_, _| {})
            .unwrap()
            .unwrap();
        assert_eq!(
            app.get_viewport(0, 0..1, 1..2).unwrap().text(0, 1),
            Some("6")
        );
        enter(&app, "A1", "6");
        assert!(!app.take_recalc_owed());
        assert!(app.undo() && app.undo());
        assert_eq!(
            app.get_viewport(0, 0..1, 1..2).unwrap().text(0, 1),
            Some("3")
        );
    }

    #[test]
    fn typing_over_a_circle_ends_it() {
        let circle = "=SUM([.A1:.C4])";
        let app = sheet(&[("A1", "1"), ("D2", circle), ("A2", circle), ("A2", "2")]);
        assert_eq!(
            app.get_viewport(0, 1..2, 3..4).unwrap().text(1, 3),
            Some("3")
        );
    }

    #[test]
    fn the_sheet_growing_moves_a_whole_column() {
        let app = sheet(&[
            ("A1", "1"),
            ("C1", "=COUNTBLANK([.B:.B])"),
            ("D1", "=[.C1]*2"),
        ]);
        enter(&app, "A9", "1");
        let shown = |col| {
            app.get_viewport(0, 0..1, col..col + 1)
                .unwrap()
                .text(0, col)
                .map(str::to_owned)
        };
        assert_eq!(shown(2).as_deref(), Some("9"));
        assert_eq!(shown(3).as_deref(), Some("18"));
    }
}
