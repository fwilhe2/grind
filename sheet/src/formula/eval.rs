// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Evaluation: an AST plus a document → a [`Value`] (ODF 1.4 Part 4 §6.4 operators, §6.3
//! conversions).
//!
//! Recursion is the dependency order: a formula reading another formula's cell evaluates that one
//! first, and a memo keeps each cell to one evaluation. Past `MAX_STACKED` levels the chain
//! moves to a list on the heap (`Engine::settle`), so no document is too deep for the stack. A
//! cell already being visited is a circular reference and yields `#NUM!` (§3.5 leaves cycles to
//! iterative-calculation settings, which grind does not have). [`crate::graph`] answers
//! reverse-dependency questions through [`Engine::area`], so it cannot disagree with this.
//!
//! What to calculate after an edit is decided in `recalc.rs`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::model::{CellValue, Document, Pos};

use super::funcs;
use super::lex::{CellRef, Op, Reference};
use super::parse::{Expr, parse};
use super::value::{FormulaError, Value, add, nearly};

/// A cell, document-wide, ordered sheet by sheet then row by row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address {
    pub sheet: usize,
    pub pos: Pos,
}

impl Address {
    #[must_use]
    pub fn new(sheet: usize, pos: Pos) -> Self {
        Self { sheet, pos }
    }
}

/// A resolved rectangle of cells — what a reference becomes once the sheet name is looked
/// up and the open axis of a whole-row or whole-column reference is bounded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area {
    pub sheet: usize,
    pub rows: Range<u32>,
    pub cols: Range<u32>,
}

impl Area {
    pub fn cells(&self) -> impl Iterator<Item = Address> + '_ {
        let sheet = self.sheet;
        self.rows.clone().flat_map(move |row| {
            self.cols
                .clone()
                .map(move |col| Address::new(sheet, Pos::new(row, col)))
        })
    }

    /// The one cell `at` as an area.
    #[must_use]
    pub fn of(at: Address) -> Self {
        Self {
            sheet: at.sheet,
            rows: at.pos.row..at.pos.row + 1,
            cols: at.pos.col..at.pos.col + 1,
        }
    }

    /// Whether `at` is in the area.
    #[must_use]
    pub fn holds(&self, at: Address) -> bool {
        at.sheet == self.sheet && self.rows.contains(&at.pos.row) && self.cols.contains(&at.pos.col)
    }

    /// The one cell, when the area is one.
    #[must_use]
    pub fn single(&self) -> Option<Address> {
        (self.rows.len() == 1 && self.cols.len() == 1)
            .then(|| Address::new(self.sheet, Pos::new(self.rows.start, self.cols.start)))
    }
}

/// The same rectangle on each of a run of sheets — a reference whose ends name two sheets (§4.8's
/// cuboid, `doc/ods-format.md` §4.6). Only a sequence reads one: everything else is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cuboid {
    pub sheets: std::ops::RangeInclusive<usize>,
    pub rows: Range<u32>,
    pub cols: Range<u32>,
}

impl Cuboid {
    /// The rectangle on each sheet, first sheet first.
    pub fn layers(&self) -> impl Iterator<Item = Area> + '_ {
        self.sheets.clone().map(|sheet| Area {
            sheet,
            rows: self.rows.clone(),
            cols: self.cols.clone(),
        })
    }
}

/// What an expression evaluates to before conversion. A reference stays a reference for as
/// long as possible: §6.3.7's sequence conversions can only tell text from a *referenced*
/// cell apart from text passed as an argument while it is still one.
#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    Value(Value),
    Area(Area),
    Cuboid(Cuboid),
    /// What an expression came to in array mode (§3.3 2.2), more than one value.
    Array(std::rc::Rc<super::array::Matrix>),
    /// §4.9 a reference list, what `~` makes: two or more areas and cuboids, in order, a cell
    /// that two of them share counted in each.
    List(Vec<Operand>),
}

impl Operand {
    /// The references this operand is, in order — itself for one, its elements for a list, and
    /// `None` for anything that is not a reference.
    fn references(self) -> Option<Vec<Operand>> {
        match self {
            Operand::Area(_) | Operand::Cuboid(_) => Some(vec![self]),
            Operand::List(list) => Some(list),
            Operand::Value(_) | Operand::Array(_) => None,
        }
    }

    /// The areas a reference covers, one per sheet of a cuboid and one per element of a list, in
    /// order; `None` when it is not a reference.
    pub(crate) fn layers(&self) -> Option<Vec<Area>> {
        match self {
            Operand::Area(area) => Some(vec![area.clone()]),
            Operand::Cuboid(cuboid) => Some(cuboid.layers().collect()),
            Operand::List(list) => {
                Some(list.iter().filter_map(Operand::layers).flatten().collect())
            }
            Operand::Value(_) | Operand::Array(_) => None,
        }
    }
}

impl From<Value> for Operand {
    fn from(v: Value) -> Self {
        Operand::Value(v)
    }
}

impl From<FormulaError> for Operand {
    fn from(e: FormulaError) -> Self {
        Operand::Value(Value::Error(e))
    }
}

/// How many levels of expression, over all the formulas being evaluated inside one another, may be
/// on the stack before another cell waits for its turn on the heap. A level costs up to 8 KB in a
/// debug build, and a WASI runtime's whole stack may be 512 KB; the formula at the end of the
/// chain still has its own [`super::parse::MAX_NESTING`] to come.
const MAX_STACKED: usize = 64;

/// Something whose evaluation may start another's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Work {
    /// A formula cell, or the cell holding an array formula.
    Cell(Address),
    /// A named expression, which comes to something else for each cell using it and in array mode.
    Name {
        name: String,
        at: Address,
        array: bool,
    },
}

pub struct Engine<'a> {
    doc: &'a Document,
    /// One evaluation per cell. Also the reason a diamond dependency is linear rather than
    /// exponential.
    cache: HashMap<Address, Value>,
    /// Each array formula's result, by the cell holding it, once for all its cells.
    matrices: HashMap<Address, super::array::Matrix>,
    /// What each named expression came to that had to wait its turn ([`Engine::settle`]).
    names: HashMap<Work, Operand>,
    visiting: HashSet<Work>,
    depth: usize,
    /// Levels of expression on the stack, over every formula there.
    pub(super) stacked: usize,
    /// What has to wait, the deepest first: not empty while the evaluation is unwinding, and every
    /// value is then meaningless.
    waiting: Vec<Work>,
    /// [`Sheet::cell_extent`] per sheet, asked once: it walks every formula, and a workbook with
    /// 300,000 formulas and twenty thousand `B45:NTQ45`s spent half its recalculation there.
    extents: std::cell::RefCell<HashMap<usize, (u32, u32)>>,
    /// Whether a formula cell reads as its cached value rather than being evaluated again
    /// ([`Engine::over_cached`]).
    cached: bool,
    /// The cells whose values stand as stored ([`Engine::over_standing`]).
    standing: Option<Standing<'a>>,
    /// What makes the evaluation stop now and then ([`Engine::in_turns`]).
    turn: Option<Turn<'a>>,
    /// Every cell read, for holding [`crate::graph::read`] to it.
    #[cfg(test)]
    pub(crate) log: std::cell::RefCell<Vec<Address>>,
    /// What each node of the formula being traced came to ([`Engine::trace`]); `None` except in
    /// the workbench.
    recorder: Option<Recorder>,
    /// Whether a function's argument is evaluated in array mode (§3.3 2.2): inside a `ForceArray`
    /// parameter or an array formula, and not in another cell's formula it reads.
    pub(super) array_mode: bool,
}

/// How long an evaluation goes on before its thread is wanted for something else, in milliseconds.
pub(crate) const TURN_MS: f64 = 40.0;

/// An evaluation that stops now and then for its thread to do something else.
struct Turn<'a> {
    /// The time, in milliseconds.
    now: &'a dyn Fn() -> f64,
    since: f64,
    /// How many cells were known when it began, and when the first more was.
    known: usize,
    grew: Option<f64>,
    over: bool,
}

impl Turn<'_> {
    /// Whether to stop. Not before anything was calculated, or the next turn would only get as far
    /// again; and what it took to get there is spent on going on, or most of the time would go
    /// into getting there.
    fn is_over(&mut self, known: usize) -> bool {
        if self.over || known == self.known {
            return self.over;
        }
        let now = (self.now)();
        let grew = *self.grew.get_or_insert(now);
        self.over = now - grew >= TURN_MS.max(grew - self.since);
        self.over
    }
}

/// Which cells an engine takes from the document rather than calculating.
#[derive(Clone, Copy)]
struct Standing<'a> {
    /// The formula cells to calculate; every other one stands.
    due: &'a HashSet<Address>,
    /// What those that stand came to, where their cell holds it differently.
    kept: &'a HashMap<Address, Value>,
}

/// The operands of one formula's nodes, keyed by node address in a tree the caller keeps alive for
/// the whole evaluation.
struct Recorder {
    /// The depth the traced formula's own nodes are evaluated at; another cell's formula or a
    /// named expression evaluates one deeper.
    depth: usize,
    seen: HashMap<*const Expr, Operand>,
}

/// What [`Engine::counted`] leaves out of a range: rows the filter hides, rows hidden by hand,
/// and cells that are subtotals themselves.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Skip {
    pub filtered: bool,
    pub by_hand: bool,
    pub nested: bool,
}

impl<'a> Engine<'a> {
    #[must_use]
    pub fn new(doc: &'a Document) -> Self {
        Self {
            doc,
            cache: HashMap::new(),
            matrices: HashMap::new(),
            names: HashMap::new(),
            visiting: HashSet::new(),
            depth: 0,
            stacked: 0,
            waiting: Vec::new(),
            extents: std::cell::RefCell::new(HashMap::new()),
            cached: false,
            standing: None,
            turn: None,
            #[cfg(test)]
            log: std::cell::RefCell::default(),
            recorder: None,
            array_mode: false,
        }
    }

    /// An engine that sees some cells holding something else — the workbench's what-if
    /// (`doc/formula-workbench.md` §3.3). Seeding the memo is the whole mechanism: every formula
    /// cell is evaluated from its formula, so anything reading an overridden cell, however
    /// indirectly, sees the override. A formula cell can be overridden too.
    #[must_use]
    pub(crate) fn with_overlay(doc: &'a Document, overlay: &HashMap<Address, Value>) -> Self {
        let mut engine = Self::new(doc);
        engine
            .cache
            .extend(overlay.iter().map(|(at, v)| (*at, v.clone())));
        engine
    }

    /// An engine that reads every formula cell's cached value instead of evaluating it — a
    /// question about what the sheet shows. Conditional-format rules evaluate through one
    /// (`crate::rule`), so drawing never recalculates, and a rule agrees with the values on screen
    /// even when they are stale, as LibreOffice's do.
    #[must_use]
    pub(crate) fn over_cached(doc: &'a Document) -> Self {
        Self {
            cached: true,
            ..Self::new(doc)
        }
    }

    /// An engine that calculates the formula cells in `due` and takes every other cell as it
    /// stands: as `kept` has it, or as stored.
    #[must_use]
    pub(crate) fn over_standing(
        doc: &'a Document,
        due: &'a HashSet<Address>,
        kept: &'a HashMap<Address, Value>,
    ) -> Self {
        Self {
            standing: Some(Standing { due, kept }),
            ..Self::new(doc)
        }
    }

    /// Stop every [`TURN_MS`] by `now`, wherever the evaluation is: [`Engine::stopped`] then says
    /// that what [`Engine::value`] answered means nothing.
    pub(crate) fn in_turns(&mut self, now: &'a dyn Fn() -> f64) {
        self.turn = Some(Turn {
            now,
            since: now(),
            known: self.cache.len(),
            grew: None,
            over: false,
        });
    }

    pub(crate) fn stopped(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.over)
    }

    /// Begin the next turn. What was calculated is kept, and the same question asked again.
    pub(crate) fn go_on(&mut self) {
        self.waiting.clear();
        self.visiting.clear();
        if let Some(turn) = self.turn.take() {
            self.in_turns(turn.now);
        }
    }

    /// The document's epoch (§3.4 `HOST-NULL-DATE`).
    pub fn null_date(&self) -> i64 {
        self.doc.null_date
    }

    /// `HOST-NULL-YEAR` (§3.4 item 7), the two-digit-year break point.
    pub fn null_year(&self) -> i64 {
        self.doc.null_year
    }

    /// The formula a cell holds, as stored — for `ISFORMULA` and `FORMULA`.
    pub(crate) fn formula_at(&self, at: Address) -> Option<&str> {
        #[cfg(test)]
        self.log.borrow_mut().push(at);
        self.doc.sheets.get(at.sheet)?.formula(at.pos)
    }

    /// The document's locale, for the functions that spell a number.
    pub(crate) fn sheet_count(&self) -> usize {
        self.doc.sheets.len()
    }

    /// The index of the sheet named `name`, matched as a reference matches it.
    pub(crate) fn sheet_named(&self, name: &str) -> Option<usize> {
        self.doc
            .sheets
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(name))
    }

    pub(crate) fn locale(&self) -> Option<&grind_core::locale::Locale> {
        self.doc.locale.as_ref()
    }

    /// `evaluate`, which starts with one piece of [`Work`], to its end whatever it reads.
    ///
    /// Evaluation that would go too deep unwinds instead, leaving in `waiting` the path to what it
    /// could not start. That path moves to the heap and is finished from its deepest end, and then
    /// `evaluate` runs again over a memo that has the answer. Each thing on the path is evaluated
    /// in the order it would have been, with the same others being visited, so a circle or a
    /// branch not taken comes out as by recursion alone.
    ///
    /// Every read settles what it starts while the stack is no more than half used, so an
    /// unwinding stops at the nearest such read rather than at the formula on top: a total over
    /// many deep chains is not started again once for each of them.
    fn settle<T>(&mut self, mut evaluate: impl FnMut(&mut Self) -> T) -> T {
        if !self.waiting.is_empty() || self.stacked > MAX_STACKED / 2 {
            return evaluate(self);
        }
        loop {
            let came_to = evaluate(self);
            if self.stopped() {
                return came_to;
            }
            // The path's far end is `evaluate`'s own work, which the loop starts again.
            let Some(own) = self.waiting.pop() else {
                return came_to;
            };
            let mut path = std::mem::take(&mut self.waiting);
            path.reverse();
            while let Some(work) = path.pop() {
                self.visiting.remove(&work);
                self.finish(&work);
                if self.stopped() {
                    return came_to;
                }
                path.extend(std::mem::take(&mut self.waiting).into_iter().rev());
            }
            self.visiting.remove(&own);
        }
    }

    /// Evaluate what waited, into the memo.
    fn finish(&mut self, work: &Work) {
        match work {
            Work::Cell(at) => {
                self.value_of_cell(*at);
            }
            Work::Name { name, at, array } => {
                let array_mode = std::mem::replace(&mut self.array_mode, *array);
                let operand = self.expression(name, *at);
                self.array_mode = array_mode;
                if self.waiting.is_empty() {
                    self.names.insert(work.clone(), operand);
                }
            }
        }
    }

    /// `evaluate` as `work`, one level deeper; `None` when `work` is already being evaluated, a
    /// circle, and when it or something it reads has to wait ([`Engine::settle`]).
    fn enter<T>(&mut self, work: Work, evaluate: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if !self.waiting.is_empty() || self.visiting.contains(&work) {
            return None;
        }
        let known = self.cache.len();
        let over = self.turn.as_mut().is_some_and(|turn| turn.is_over(known));
        if over || self.stacked >= MAX_STACKED {
            self.waiting.push(work);
            return None;
        }
        self.visiting.insert(work.clone());
        self.depth += 1;
        self.stacked += 1;
        let came_to = evaluate(self);
        self.stacked -= 1;
        self.depth -= 1;
        if !self.waiting.is_empty() {
            self.waiting.push(work);
            return None;
        }
        self.visiting.remove(&work);
        Some(came_to)
    }

    /// `expr` evaluated in array mode in cell `at`: a reference as the values of its cells.
    pub(crate) fn matrix(&mut self, expr: &Expr, at: Address) -> super::array::Matrix {
        self.settle(|engine| super::array::evaluate(engine, expr, at))
    }

    /// The value of a cell: its formula recalculated, or its stored value if it has none.
    pub fn value(&mut self, at: Address) -> Value {
        self.settle(|engine| engine.value_of_cell(at))
    }

    fn value_of_cell(&mut self, at: Address) -> Value {
        #[cfg(test)]
        self.log.borrow_mut().push(at);
        if let Some(Standing { due, kept }) = self.standing
            && !due.contains(&at)
            && let Some(sheet) = self.doc.sheet(at.sheet)
        {
            return (kept.get(&at).cloned()).unwrap_or_else(|| from_cell(sheet.get(at.pos)));
        }
        if let Some(cached) = self.cache.get(&at) {
            return cached.clone();
        }
        let Some(sheet) = self.doc.sheet(at.sheet) else {
            return Value::Error(FormulaError::Ref);
        };
        if let Some((anchor, _)) = sheet.matrix_at(at.pos).filter(|_| !self.cached) {
            return match self.element(at, anchor) {
                Some(value) => {
                    self.cache.insert(at, value.clone());
                    value
                }
                None => Value::Error(FormulaError::Num),
            };
        }
        let Some(formula) = sheet.formula(at.pos).filter(|_| !self.cached) else {
            return from_cell(sheet.get(at.pos));
        };
        let formula = formula.to_owned();
        let Some(value) = self.result(&formula, at) else {
            return Value::Error(FormulaError::Num);
        };
        self.cache.insert(at, value.clone());
        value
    }

    /// The element of the array formula held in `anchor` that cell `at` shows (§3.3 2.2.3: a
    /// result one row or column short of the span is repeated, and a place beyond it is `#N/A`).
    /// `None` as for [`Engine::enter`].
    fn element(&mut self, at: Address, anchor: Pos) -> Option<Value> {
        let held = Address::new(at.sheet, anchor);
        if !self.matrices.contains_key(&held) {
            let Some(formula) = self.formula_at(held).map(str::to_owned) else {
                return Some(
                    self.doc
                        .sheet(at.sheet)
                        .map_or(Value::Empty, |s| from_cell(s.get(at.pos))),
                );
            };
            let matrix = self.enter(Work::Cell(held), |engine| match parse(&formula) {
                Ok(expr) => super::array::evaluate(engine, &expr, held),
                Err(_) => super::array::Matrix::single(Value::Error(FormulaError::Name)),
            })?;
            self.matrices.insert(held, matrix);
        }
        let (row, col) = (at.pos.row - anchor.row, at.pos.col - anchor.col);
        Some(stored(self.matrices[&held].get(row as usize, col as usize)))
    }

    /// Whether `SUBTOTAL` or `AGGREGATE` counts this cell: not when `skip` leaves out its row —
    /// hidden by the filter ([`crate::model::Sheet::row_hidden`], what every renderer draws) or
    /// by hand — nor, with `skip.nested`, when its own formula calls either function, so a grand
    /// total over subtotals does not count them twice.
    pub(crate) fn counted(&self, at: Address, skip: Skip) -> bool {
        let Some(sheet) = self.doc.sheet(at.sheet) else {
            return true;
        };
        let row = at.pos.row;
        if (skip.by_hand && sheet.row_manually_hidden(row))
            || (skip.filtered
                && sheet.row_hidden(row, self.doc.null_date, self.doc.locale.as_ref()))
        {
            return false;
        }
        !(skip.nested
            && sheet.formula(at.pos).is_some_and(|formula| {
                super::funcs::used(formula).is_some_and(|names| {
                    names
                        .iter()
                        .any(|n| n == "SUBTOTAL" || n == "COM.MICROSOFT.AGGREGATE")
                })
            }))
    }

    /// Evaluate a formula as if it sat in cell `at` — which matters: implied intersection
    /// (§6.3.3) and every relative reference are relative to that cell.
    pub fn eval(&mut self, formula: &str, at: Address) -> Value {
        self.settle(|engine| engine.result(formula, at))
            .unwrap_or(Value::Error(FormulaError::Num))
    }

    /// [`Engine::eval`], `None` as for [`Engine::enter`].
    fn result(&mut self, formula: &str, at: Address) -> Option<Value> {
        let value = self.enter(Work::Cell(at), |engine| {
            let array_mode = std::mem::replace(&mut engine.array_mode, false);
            let value = match parse(formula) {
                Ok(expr) => engine.value_of(&expr, at),
                // §5.7 asks for "some Error value other than #N/A" for what an evaluator cannot
                // handle; a formula that is not OpenFormula is the same situation.
                Err(_) => Value::Error(FormulaError::Name),
            };
            engine.array_mode = array_mode;
            value
        })?;
        Some(stored(value))
    }

    /// [`Engine::eval`] over a tree the caller already parsed, keeping what every node came to —
    /// the workbench's trace (`doc/formula-workbench.md` §3.2). A node missing from the map was
    /// never evaluated (the branch `IF` did not take), which is how a trace differs from
    /// evaluating each sub-expression alone. The first answer for a node is kept.
    pub(crate) fn trace(
        &mut self,
        expr: &Expr,
        at: Address,
    ) -> (Value, HashMap<*const Expr, Operand>) {
        self.settle(|engine| {
            engine.enter(Work::Cell(at), |engine| {
                engine.recorder = Some(Recorder {
                    depth: engine.depth,
                    seen: HashMap::new(),
                });
                let operand = engine.operand(expr, at);
                let seen = engine.recorder.take().map_or_default(|r| r.seen);
                (stored(engine.scalar(operand, at)), seen)
            })
        })
        .unwrap_or_else(|| (Value::Error(FormulaError::Num), HashMap::new()))
    }

    /// Evaluate an expression to an operand — a value, or a reference still in one piece.
    pub fn operand(&mut self, expr: &Expr, at: Address) -> Operand {
        self.stacked += 1;
        let operand = self.operand_of(expr, at);
        self.stacked -= 1;
        if let Some(recorder) = self.recorder.as_mut()
            && recorder.depth == self.depth
        {
            recorder
                .seen
                .entry(std::ptr::from_ref::<Expr>(expr))
                .or_insert_with(|| operand.clone());
        }
        operand
    }

    fn operand_of(&mut self, expr: &Expr, at: Address) -> Operand {
        match expr {
            Expr::Number(n) => Value::number(*n).into(),
            Expr::Text(s) => Value::Text(s.clone()).into(),
            Expr::Error(e) => Value::Error(*e).into(),
            Expr::Empty => Value::Empty.into(),
            Expr::Paren(inner) => self.operand(inner, at),
            Expr::Ref(reference) => self
                .reference(reference, at)
                .unwrap_or_else(|| FormulaError::Ref.into()),
            Expr::Name(name) => self.named(name, at),
            Expr::Call { name, args } if name.eq_ignore_ascii_case("INDEX") => self.index(args, at),
            Expr::Call { name, args } if name.eq_ignore_ascii_case("OFFSET") => {
                self.offset(args, at)
            }
            Expr::Call { name, args } if name.eq_ignore_ascii_case("INDIRECT") => {
                self.indirect(args, at)
            }
            Expr::Call { name, args } => {
                // An array even of one element, so ROWS and INDEX can take it.
                if let Some(matrix) = funcs::call_array(self, name, args, at) {
                    return Operand::Array(std::rc::Rc::new(matrix));
                }
                super::array::spread_call(self, name, args, at)
                    .unwrap_or_else(|| funcs::call(self, name, args, at).into())
            }
            Expr::Prefix(op, operand) => match self.operand(operand, at) {
                array @ Operand::Array(_) => {
                    super::array::spread(self, vec![array], at, |v| prefix(*op, v[0].clone()))
                }
                other => prefix(*op, self.scalar(other, at)).into(),
            },
            // The only postfix operator is `%` (§6.4.14).
            Expr::Postfix(_, operand) => match self.operand(operand, at) {
                array @ Operand::Array(_) => {
                    super::array::spread(self, vec![array], at, |v| percent(v[0].clone()))
                }
                other => percent(self.scalar(other, at)).into(),
            },
            Expr::Binary(op, lhs, rhs) => self.binary(*op, lhs, rhs, at),
            Expr::Array(rows) => {
                super::array::inline(rows).map_or_else(Operand::from, super::array::operand)
            }
        }
    }

    /// §6.14.6 `INDEX` over a reference: the cell, row or column it picks, still a reference, so
    /// it can end a range (`[.B1]:INDEX(…)`) or be a sequence. A zero or omitted row or column is
    /// the whole of it; past the area is `#REF!`. Any other `DataSource` is no area to pick from
    /// outside an array (`array.rs` evaluates one inside).
    fn index(&mut self, args: &[Expr], at: Address) -> Operand {
        if args.is_empty() || args.len() > 4 {
            return FormulaError::Value.into();
        }
        let (source, many) = match self.operand(&args[0], at) {
            Operand::Area(source) => (source, false),
            // §6.14.6 `AreaNumber` picks one of a list's references, the first when omitted.
            Operand::List(list) => {
                let picked = match args.get(3) {
                    None | Some(Expr::Empty) => Ok(1.0),
                    Some(arg) => self.value_of(arg, at).to_number().map(f64::trunc),
                };
                match picked {
                    Ok(n) if n < 1.0 => return FormulaError::Value.into(),
                    Ok(n) => match list.into_iter().nth(n as usize - 1) {
                        Some(Operand::Area(area)) => (area, true),
                        _ => return FormulaError::Ref.into(),
                    },
                    Err(error) => return error.into(),
                }
            }
            // The oracle's answer for a reference across sheets: no one area to pick from.
            Operand::Cuboid(_) => return FormulaError::Ref.into(),
            Operand::Array(_) => {
                return super::array::operand(super::array::index(self, args, at));
            }
            Operand::Value(_) => return FormulaError::Value.into(),
        };
        let mut number = |i: usize| match args.get(i) {
            None | Some(Expr::Empty) => Ok(0),
            Some(arg) => self.value_of(arg, at).to_number().map(|n| n.trunc() as i64),
        };
        let picked = (|| {
            let (mut row, mut col, area) = (number(1)?, number(2)?, number(3)?);
            // A row of cells is counted along: the one index into it is its column.
            if args.len() == 2 && source.rows.len() == 1 {
                (row, col) = (0, row);
            }
            if row < 0 || col < 0 {
                return Err(FormulaError::Value);
            }
            if area > 1 && !many {
                return Err(FormulaError::Ref);
            }
            let axis = |index: i64, range: Range<u32>| match index {
                0 => Ok(range),
                i if i as u64 <= u64::from(range.end - range.start) => {
                    let at = range.start + i as u32 - 1;
                    Ok(at..at + 1)
                }
                _ => Err(FormulaError::Ref),
            };
            Ok(Area {
                sheet: source.sheet,
                rows: axis(row, source.rows.clone())?,
                cols: axis(col, source.cols.clone())?,
            })
        })();
        match picked {
            Ok(area) => Operand::Area(area),
            Err(error) => error.into(),
        }
    }

    /// §6.14.11 `OFFSET(R; RowOffset; ColumnOffset; NewHeight; NewWidth)`: `R` moved and, where
    /// given, resized — a reference. One that would leave the sheet, or a size below one, is
    /// `#REF!`: no such reference can exist (the oracle answers `Err:502`).
    fn offset(&mut self, args: &[Expr], at: Address) -> Operand {
        if !(3..=5).contains(&args.len()) {
            return FormulaError::Value.into();
        }
        let Operand::Area(source) = self.operand(&args[0], at) else {
            return FormulaError::Value.into();
        };
        let mut number = |i: usize| -> Result<Option<i64>, FormulaError> {
            match args.get(i) {
                None | Some(Expr::Empty) => Ok(None),
                Some(arg) => Ok(Some(funcs::whole(self.value_of(arg, at).to_number()?))),
            }
        };
        let moved = (|| {
            let (down, right) = (number(1)?.unwrap_or(0), number(2)?.unwrap_or(0));
            let height = number(3)?.unwrap_or(i64::from(source.rows.end - source.rows.start));
            let width = number(4)?.unwrap_or(i64::from(source.cols.end - source.cols.start));
            let top = i64::from(source.rows.start) + down;
            let left = i64::from(source.cols.start) + right;
            let fits = |start: i64, size: i64, max: u32| {
                size >= 1 && start >= 0 && start + size <= i64::from(max)
            };
            if !fits(top, height, crate::MAX_ROWS) || !fits(left, width, crate::MAX_COLS) {
                return Err(FormulaError::Ref);
            }
            Ok(Area {
                sheet: source.sheet,
                rows: top as u32..(top + height) as u32,
                cols: left as u32..(left + width) as u32,
            })
        })();
        match moved {
            Ok(area) => Operand::Area(area),
            Err(error) => error.into(),
        }
    }

    /// §6.14.7 `INDIRECT(Ref; A1)`: the reference a text spells — in A1 style a cell or range with
    /// `.` or `!` before a sheet's name, or a named range; with `A1` false in R1C1 style. Text
    /// that names nothing is `#REF!`.
    fn indirect(&mut self, args: &[Expr], at: Address) -> Operand {
        if !(1..=2).contains(&args.len()) {
            return FormulaError::Value.into();
        }
        let text = match self.value_of(&args[0], at) {
            Value::Text(text) => text,
            Value::Error(error) => return error.into(),
            _ => return FormulaError::Ref.into(),
        };
        let a1 = match args.get(1) {
            None | Some(Expr::Empty) => true,
            Some(arg) => match self.value_of(arg, at).to_logical() {
                Ok(a1) => a1,
                Err(error) => return error.into(),
            },
        };
        let text = text.trim();
        if a1 && self.doc.name(text).is_some() {
            return self.named(text, at);
        }
        let reference = if a1 {
            crate::a1::parse(&bang_to_dot(text)).ok()
        } else {
            r1c1(text, at.pos)
        };
        match reference.and_then(|reference| self.area(&reference, at)) {
            Some(area) => Operand::Area(area),
            None => FormulaError::Ref.into(),
        }
    }

    /// §5.11: a named expression is evaluated here, its relative references relative to the cell
    /// that used the name. `X` defined as `X+1` is a circle.
    fn named(&mut self, name: &str, at: Address) -> Operand {
        let work = Work::Name {
            name: name.to_lowercase(),
            at,
            array: self.array_mode,
        };
        if let Some(operand) = self.names.get(&work) {
            return operand.clone();
        }
        self.settle(|engine| engine.expression(name, at))
    }

    fn expression(&mut self, name: &str, at: Address) -> Operand {
        // §5.12: an unrecognised name is exactly what #NAME? reports.
        let Some(Ok(expr)) = self.doc.name(name).map(parse) else {
            return FormulaError::Name.into();
        };
        let work = Work::Name {
            name: name.to_lowercase(),
            at,
            array: self.array_mode,
        };
        self.enter(work, |engine| engine.operand(&expr, at))
            .unwrap_or_else(|| FormulaError::Num.into())
    }

    fn binary(&mut self, op: Op, lhs: &Expr, rhs: &Expr, at: Address) -> Operand {
        // The reference operators work on references, so they take their operands before
        // anything is converted to a scalar.
        match op {
            Op::Range | Op::Intersect | Op::Union => {
                let (left, right) = match (self.operand(lhs, at), self.operand(rhs, at)) {
                    // An operand that failed says why.
                    (Operand::Value(Value::Error(e)), _) | (_, Operand::Value(Value::Error(e))) => {
                        return e.into();
                    }
                    (left, right) => match (left.references(), right.references()) {
                        (Some(left), Some(right)) => (left, right),
                        _ => return FormulaError::Value.into(),
                    },
                };
                let most = match op {
                    Op::Range => 1,
                    Op::Intersect => left.len().saturating_mul(right.len()),
                    _ => left.len() + right.len(),
                };
                if most > MAX_LIST {
                    return FormulaError::Num.into();
                }
                match op {
                    Op::Range => range(left.into_iter().chain(right)),
                    Op::Intersect => intersection(&left, &right),
                    // §6.4.13: the left references, then the right ones.
                    _ => Operand::List(left.into_iter().chain(right).collect()),
                }
            }
            _ => {
                let (left, right) = (self.operand(lhs, at), self.operand(rhs, at));
                if matches!(left, Operand::Array(_)) || matches!(right, Operand::Array(_)) {
                    return super::array::spread(self, vec![left, right], at, |v| {
                        scalar_binary(op, v[0].clone(), v[1].clone())
                    });
                }
                let (left, right) = (self.scalar(left, at), self.scalar(right, at));
                scalar_binary(op, left, right).into()
            }
        }
    }

    /// Evaluate an expression and reduce it to a single value.
    pub(crate) fn value_of(&mut self, expr: &Expr, at: Address) -> Value {
        let operand = self.operand(expr, at);
        self.scalar(operand, at)
    }

    /// §6.3.2 Conversion to Scalar, including §6.3.3's implied intersection — which a cuboid has
    /// no one answer to.
    pub fn scalar(&mut self, operand: Operand, at: Address) -> Value {
        match operand {
            Operand::Value(v) => v,
            Operand::Cuboid(_) | Operand::List(_) => Value::Error(FormulaError::Value),
            Operand::Array(matrix) => matrix.get(0, 0),
            Operand::Area(area) => {
                if let Some(cell) = area.single() {
                    return self.value(cell);
                }
                // Implied intersection: the row and the column the *formula* sits in.
                let rows = area.rows.contains(&at.pos.row);
                let cols = area.cols.contains(&at.pos.col);
                let cell = match (rows, cols, area.rows.len(), area.cols.len()) {
                    (true, _, _, 1) => Pos::new(at.pos.row, area.cols.start),
                    (_, true, 1, _) => Pos::new(area.rows.start, at.pos.col),
                    _ => return Value::Error(FormulaError::Value),
                };
                self.value(Address::new(area.sheet, cell))
            }
        }
    }

    /// §6.3.7 Conversion to `NumberSequence` over a whole area — the referenced-cells case,
    /// where text and empty cells are skipped rather than converted, and so the cells past what
    /// the sheet holds are not visited: `SUM([.B2:.B1048576])` reads as far as the data goes.
    pub(crate) fn numbers_in(
        &mut self,
        area: &Area,
        out: &mut Vec<f64>,
    ) -> Result<(), FormulaError> {
        let (rows, cols) = self.extent(area.sheet);
        let held = Area {
            sheet: area.sheet,
            rows: area.rows.start..area.rows.end.min(rows),
            cols: area.cols.start..area.cols.end.min(cols),
        };
        let cells: Vec<Address> = held.cells().collect();
        numbers_of(cells.into_iter().map(|cell| self.value(cell)), out)
    }

    /// Every value in an area, in row-major order, for the functions that care about more
    /// than numbers (`COUNTA`, `ISBLANK`, the lookups).
    pub(crate) fn values_in(&mut self, area: &Area) -> Vec<Value> {
        area.cells()
            .collect::<Vec<_>>()
            .into_iter()
            .map(|cell| self.value(cell))
            .collect()
    }

    /// A reference resolved to the operand it denotes: one sheet's [`Area`], or a [`Cuboid`] when
    /// its two ends name different sheets, in either order. `None` where [`Engine::area`] is.
    pub fn reference(&self, reference: &Reference, at: Address) -> Option<Operand> {
        let Some(end) = reference.end.as_ref() else {
            return self.area(reference, at).map(Operand::Area);
        };
        let (first, last) = (
            self.sheet_index(&reference.start, at)?,
            self.sheet_index(end, at)?,
        );
        if first == last || reference.source.is_some() {
            return self.area(reference, at).map(Operand::Area);
        }
        let sheets = first.min(last)..=first.max(last);
        let layers: Vec<Area> = sheets
            .clone()
            .filter_map(|sheet| {
                let flat = |cell: &CellRef| CellRef {
                    sheet: None,
                    ..cell.clone()
                };
                let flat = Reference {
                    source: None,
                    start: flat(&reference.start),
                    end: Some(flat(end)),
                };
                self.area(&flat, Address::new(sheet, at.pos))
            })
            .collect();
        // Every layer has the same rectangle unless a whole row or column is bounded by each
        // sheet's extent: the cuboid takes the largest.
        let rows = layers.iter().map(|l| l.rows.end).max()?;
        let cols = layers.iter().map(|l| l.cols.end).max()?;
        Some(Operand::Cuboid(Cuboid {
            sheets,
            rows: layers[0].rows.start..rows,
            cols: layers[0].cols.start..cols,
        }))
    }

    /// A reference (§5.8) resolved against this document; `None` when the sheet does not exist
    /// (`#REF!`), or when its ends name two sheets ([`Engine::reference`] resolves those). Public so [`crate::graph`] resolves references with the same function the
    /// evaluator uses.
    pub fn area(&self, reference: &Reference, at: Address) -> Option<Area> {
        // An external document is not open, so nothing in it can be read (§5.8 Source).
        if reference.source.is_some() {
            return None;
        }
        let sheet = self.sheet_index(&reference.start, at)?;
        let end = reference.end.as_ref().unwrap_or(&reference.start);
        if self.sheet_index(end, at)? != sheet {
            return None; // a cuboid; see the range operator.
        }
        // A whole column or row is bounded by what the sheet uses (values and formulas only,
        // `Sheet::cell_extent`): cells past it are empty and contribute nothing.
        let extent = || self.extent(sheet);
        self.doc.sheet(sheet)?;
        let axis = |a: Option<u32>, b: Option<u32>, used: fn((u32, u32)) -> u32| match (a, b) {
            (Some(a), Some(b)) => a.min(b)..a.max(b) + 1,
            _ => 0..used(extent()),
        };
        Some(Area {
            sheet,
            rows: axis(
                reference.start.row.map(|a| a.index),
                end.row.map(|a| a.index),
                |extent| extent.0,
            ),
            cols: axis(
                reference.start.col.map(|a| a.index),
                end.col.map(|a| a.index),
                |extent| extent.1,
            ),
        })
    }

    /// [`Sheet::cell_extent`] of `sheet`, asked once per engine.
    fn extent(&self, sheet: usize) -> (u32, u32) {
        *self.extents.borrow_mut().entry(sheet).or_insert_with(|| {
            self.doc
                .sheet(sheet)
                .map_or((0, 0), crate::Sheet::cell_extent)
        })
    }

    fn sheet_index(&self, cell: &CellRef, at: Address) -> Option<usize> {
        match &cell.sheet {
            // §5.8: no sheet locator means the sheet the formula is evaluated on.
            None => Some(at.sheet),
            // Sheet names are matched case-insensitively, as names are throughout §5.11.
            Some(name) => self
                .doc
                .sheets
                .iter()
                .position(|s| s.name.eq_ignore_ascii_case(name)),
        }
    }
}

/// One sheet's area as a cuboid one sheet deep.
pub(crate) fn cuboid_of(area: Area) -> Cuboid {
    Cuboid {
        sheets: area.sheet..=area.sheet,
        rows: area.rows,
        cols: area.cols,
    }
}

/// The most references one list may hold: names that each use the next one twice double it with
/// every name.
const MAX_LIST: usize = 1 << 10;

/// §6.4.11: the smallest cuboid containing every reference, each element of a list included.
fn range(references: impl Iterator<Item = Operand>) -> Operand {
    let cuboid = |operand: Operand| match operand {
        Operand::Area(area) => Some(cuboid_of(area)),
        Operand::Cuboid(cuboid) => Some(cuboid),
        _ => None,
    };
    let mut cuboids = references.filter_map(cuboid);
    let Some(first) = cuboids.next() else {
        return FormulaError::Value.into();
    };
    cuboids.fold(bounding(&first, &first), |sum, next| match sum {
        Operand::Area(area) => bounding(&cuboid_of(area), &next),
        Operand::Cuboid(sum) => bounding(&sum, &next),
        other => other,
    })
}

/// §6.4.12: each left reference intersected with each right one, those with no cell in common
/// left out; none left is `#NULL!`. A reference across sheets has no one intersection.
fn intersection(left: &[Operand], right: &[Operand]) -> Operand {
    let mut list = Vec::new();
    for a in left {
        for b in right {
            let (Operand::Area(a), Operand::Area(b)) = (a, b) else {
                return FormulaError::Value.into();
            };
            list.extend(intersect(a, b).map(Operand::Area));
        }
    }
    match list.len() {
        0 => FormulaError::Null.into(),
        1 => list.remove(0),
        _ => Operand::List(list),
    }
}

/// The smallest cuboid containing both — an [`Area`] when that is one sheet.
pub(crate) fn bounding(a: &Cuboid, b: &Cuboid) -> Operand {
    let first = *a.sheets.start().min(b.sheets.start());
    let last = *a.sheets.end().max(b.sheets.end());
    let rows = a.rows.start.min(b.rows.start)..a.rows.end.max(b.rows.end);
    let cols = a.cols.start.min(b.cols.start)..a.cols.end.max(b.cols.end);
    if first == last {
        Operand::Area(Area {
            sheet: first,
            rows,
            cols,
        })
    } else {
        Operand::Cuboid(Cuboid {
            sheets: first..=last,
            rows,
            cols,
        })
    }
}

pub(crate) fn intersect(a: &Area, b: &Area) -> Option<Area> {
    if a.sheet != b.sheet {
        return None;
    }
    let rows = a.rows.start.max(b.rows.start)..a.rows.end.min(b.rows.end);
    let cols = a.cols.start.max(b.cols.start)..a.cols.end.min(b.cols.end);
    (!rows.is_empty() && !cols.is_empty()).then_some(Area {
        sheet: a.sheet,
        rows,
        cols,
    })
}

/// §6.3.7 over values a range or an array holds: the numbers, text and logical values skipped, the
/// first error the answer.
pub(crate) fn numbers_of(
    values: impl IntoIterator<Item = Value>,
    out: &mut Vec<f64>,
) -> Result<(), FormulaError> {
    for value in values {
        match value {
            Value::Number(n) => out.push(n),
            Value::Error(e) => return Err(e),
            Value::Empty | Value::Text(_) | Value::Bool(_) => {}
        }
    }
    Ok(())
}

/// A formula's result as its cell holds it: ODF has no empty value type to store (§4.7), so an
/// empty result is 0 (§6.3.5) — `=[.A1]` over nothing is 0, not a second empty cell.
fn stored(result: Value) -> Value {
    match result {
        Value::Empty => Value::Number(0.0),
        result => result,
    }
}

/// A stored cell as a value. The reader keeps a formula's cached result here too, which is
/// what recalculation replaces.
#[must_use]
pub(crate) fn from_cell(cell: CellValue) -> Value {
    match cell {
        CellValue::Empty => Value::Empty,
        CellValue::Number(n) => Value::Number(n),
        CellValue::Text(s) => Value::Text(s),
        CellValue::Bool(b) => Value::Bool(b),
    }
}

/// A computed value on its way back into a cell — the inverse of `from_cell`. An error becomes
/// its name as text, which is what LibreOffice writes (`doc/ods-format.md` §6) and what the reader
/// takes back.
#[must_use]
pub fn to_cell(value: Value) -> CellValue {
    match value {
        Value::Empty => CellValue::Empty,
        Value::Number(n) => CellValue::Number(n),
        Value::Text(s) => CellValue::Text(s),
        Value::Bool(b) => CellValue::Bool(b),
        Value::Error(e) => CellValue::Text(e.name().to_owned()),
    }
}

/// A prefix operator applied to a value: §6.4.15 is explicit that prefix `+` converts
/// nothing at all, and `-` negates a number (§6.4.16).
pub(crate) fn prefix(op: Op, value: Value) -> Value {
    match op {
        Op::Add => value,
        _ => match value.to_number() {
            Ok(n) => Value::number(-n),
            Err(e) => Value::Error(e),
        },
    }
}

/// Postfix `%` applied to a value (§6.4.14).
pub(crate) fn percent(value: Value) -> Value {
    match value.to_number() {
        Ok(n) => Value::number(n / 100.0),
        Err(e) => Value::Error(e),
    }
}

/// The arithmetic, comparison and concatenation operators (§6.4.2–§6.4.10).
pub(crate) fn scalar_binary(op: Op, left: Value, right: Value) -> Value {
    // §4.6: an operator given an error returns that error. Left first, arbitrarily but
    // consistently.
    if let Some(e) = left.error().or_else(|| right.error()) {
        return Value::Error(e);
    }
    match op {
        Op::Concat => match (left.to_text(), right.to_text()) {
            (Ok(a), Ok(b)) => Value::Text(a + &b),
            (Err(e), _) | (_, Err(e)) => Value::Error(e),
        },
        Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge => compare(op, &left, &right),
        _ => {
            let (a, b) = match (left.to_number(), right.to_number()) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(e), _) | (_, Err(e)) => return Value::Error(e),
            };
            match op {
                Op::Add => Value::number(add(a, b)),
                Op::Sub => Value::number(add(a, -b)),
                Op::Mul => Value::number(a * b),
                // §6.4.5: "Dividing by zero returns an Error", and §5.12 names which.
                Op::Div if b == 0.0 => Value::Error(FormulaError::DivZero),
                Op::Div => Value::number(a / b),
                Op::Pow => Value::number(a.powf(b)),
                _ => unreachable!("{op:?} is not an arithmetic operator"),
            }
        }
    }
}

/// §6.4.7 `=`, §6.4.8 `<>` and §6.4.9 the ordered comparisons, with two host choices:
///
/// * Text compares case-insensitively (§6.4.7's `HOST-CASE-SENSITIVE`, off in LibreOffice).
/// * Across types, numbers sort before text and text before logicals (§6.4.9 leaves it
///   implementation-defined).
///
/// Empty converts to whatever the other side is, so `[.A1]=0` and `[.A1]=""` are both true of a
/// blank cell.
fn compare(op: Op, left: &Value, right: &Value) -> Value {
    use std::cmp::Ordering;
    let Some(ordering) = order(left, right) else {
        // A NaN cannot reach a cell (`Value::number`), so this is unreachable in practice.
        return Value::Error(FormulaError::Num);
    };
    Value::Bool(match op {
        Op::Eq => ordering == Ordering::Equal,
        Op::Ne => ordering != Ordering::Equal,
        Op::Lt => ordering == Ordering::Less,
        Op::Le => ordering != Ordering::Greater,
        Op::Gt => ordering == Ordering::Greater,
        _ => ordering != Ordering::Less,
    })
}

/// How two values sort, by `compare`'s rules — also the lookup functions' order (§6.14.9: "Numbers
/// before Text, Text before Logicals"). Numbers a rounding error apart are equal, so this order is
/// for looking a value up and not for sorting.
#[must_use]
pub fn order(left: &Value, right: &Value) -> Option<std::cmp::Ordering> {
    match (coerce_empty(left, right), coerce_empty(right, left)) {
        (Value::Number(a), Value::Number(b)) if nearly(a, b) => Some(std::cmp::Ordering::Equal),
        (Value::Number(a), Value::Number(b)) => a.partial_cmp(&b),
        (Value::Text(a), Value::Text(b)) => Some(compare_text(&a, &b)),
        (Value::Bool(a), Value::Bool(b)) => Some(a.cmp(&b)),
        (a, b) => Some(rank(&a).cmp(&rank(&b))),
    }
}

/// An empty cell takes the type of what it is compared against.
fn coerce_empty(value: &Value, other: &Value) -> Value {
    match (value, other) {
        (Value::Empty, Value::Number(_)) => Value::Number(0.0),
        (Value::Empty, Value::Text(_)) => Value::Text(String::new()),
        (Value::Empty, Value::Bool(_)) => Value::Bool(false),
        (v, _) => v.clone(),
    }
}

fn compare_text(a: &str, b: &str) -> std::cmp::Ordering {
    // ponytail: code-point order after case folding, not locale collation (§6.4.9 allows a host
    // collation). Wrong only for ordering accented text.
    a.to_lowercase().cmp(&b.to_lowercase())
}

/// Cross-type ordering, low to high.
fn rank(value: &Value) -> u8 {
    match value {
        Value::Empty => 0,
        Value::Number(_) => 1,
        Value::Text(_) => 2,
        Value::Bool(_) => 3,
        Value::Error(_) => 4,
    }
}

/// A reference typed with Excel's `!` before the cell (`Other!A1`, `'My Sheet'!A1`) in ODF's `.`
/// spelling; a `!` inside a quoted sheet name stays.
fn bang_to_dot(text: &str) -> String {
    let mut quoted = false;
    text.chars()
        .map(|c| match c {
            '\'' => {
                quoted = !quoted;
                c
            }
            '!' if !quoted => '.',
            c => c,
        })
        .collect()
}

/// A reference in R1C1 style (`R3C2`, `R[-1]C[2]`, `R1C2:R3C2`, an optional `Sheet!` or `Sheet.`
/// before it), relative parts counted from `at`.
fn r1c1(text: &str, at: Pos) -> Option<Reference> {
    let (sheet, cells) = match text.rfind(['!', '.']) {
        Some(split) => (
            Some(text[..split].trim_matches('\'').to_owned()),
            &text[split + 1..],
        ),
        None => (None, text),
    };
    let axis = |part: &str, from: u32| -> Option<super::lex::Axis> {
        if let Some(relative) = part.strip_prefix('[').and_then(|p| p.strip_suffix(']')) {
            let index = i64::from(from).checked_add(relative.parse().ok()?)?;
            return Some(super::lex::Axis {
                index: u32::try_from(index).ok()?,
                absolute: false,
            });
        }
        if part.is_empty() {
            return Some(super::lex::Axis {
                index: from,
                absolute: false,
            });
        }
        Some(super::lex::Axis {
            index: part.parse::<u32>().ok()?.checked_sub(1)?,
            absolute: true,
        })
    };
    let cell = |spelled: &str| -> Option<CellRef> {
        let upper = spelled.trim().to_ascii_uppercase();
        let rest = upper.strip_prefix('R')?;
        let c = rest.find('C')?;
        Some(CellRef {
            sheet: sheet.clone(),
            sheet_absolute: sheet.is_some(),
            row: Some(axis(&rest[..c], at.row)?),
            col: Some(axis(&rest[c + 1..], at.col)?),
        })
    };
    let (start, end) = match cells.split_once(':') {
        Some((start, end)) => (cell(start)?, Some(cell(end)?)),
        None => (cell(cells)?, None),
    };
    Some(Reference {
        source: None,
        start,
        end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Sheet;

    /// A one-sheet document from a grid of literals, `None` for an empty cell.
    fn doc(cells: &[(u32, u32, CellValue)], formulas: &[(u32, u32, &str)]) -> Document {
        let mut sheet = Sheet::new("Sheet1");
        for (row, col, value) in cells {
            sheet.set(Pos::new(*row, *col), value.clone());
        }
        for (row, col, formula) in formulas {
            sheet.set_formula(Pos::new(*row, *col), (*formula).to_owned());
        }
        Document {
            sheets: vec![sheet],
            ..Default::default()
        }
    }

    fn eval(formula: &str) -> Value {
        let document = Document::default();
        Engine::new(&document).eval(formula, Address::new(0, Pos::new(0, 0)))
    }

    #[test]
    fn an_array_formula_s_rows_count_in_a_whole_column_and_a_long_range() {
        let mut d = doc(&[], &[(0, 2, "={1|2|3|4}")]);
        d.sheets[0].set_matrix(
            Pos::new(0, 2),
            Some(crate::model::Span { cols: 1, rows: 4 }),
        );
        let sum = |formula: &str| Engine::new(&d).eval(formula, Address::new(0, Pos::new(0, 0)));
        assert_eq!(sum("=SUM([.C:.C])"), Value::Number(10.0));
        assert_eq!(sum("=SUM([.C1:.C1048576])"), Value::Number(10.0));
        assert_eq!(sum("=COUNT([.C1:.C99])"), Value::Number(4.0));

        let mut d = doc(&[], &[(0, 0, "={1;2;3}")]);
        d.sheets[0].set_matrix(
            Pos::new(0, 0),
            Some(crate::model::Span { cols: 3, rows: 1 }),
        );
        let sum = |formula: &str| Engine::new(&d).eval(formula, Address::new(0, Pos::new(5, 5)));
        assert_eq!(sum("=SUM([.1:.1])"), Value::Number(6.0));
    }

    #[test]
    fn a_formula_alone_on_the_last_row_or_column_counts_in_a_whole_one() {
        let d = doc(&[], &[(5, 0, "=7"), (0, 4, "=8")]);
        let sum = |formula: &str| Engine::new(&d).eval(formula, Address::new(0, Pos::new(9, 9)));
        assert_eq!(sum("=SUM([.A:.A])"), Value::Number(7.0));
        assert_eq!(sum("=SUM([.1:.1])"), Value::Number(8.0));
    }

    #[test]
    fn arithmetic_is_arithmetic() {
        assert_eq!(eval("=1+2*3"), Value::Number(7.0));
        assert_eq!(eval("=(1+2)*3"), Value::Number(9.0));
        assert_eq!(eval("=-2^2"), Value::Number(4.0)); // §5.5 Note 1
        assert_eq!(eval("=7-2-3"), Value::Number(2.0));
        assert_eq!(eval("=50%"), Value::Number(0.5));
        assert_eq!(eval("=\"a\"&\"b\""), Value::Text("ab".into()));
    }

    #[test]
    fn dividing_by_zero_is_an_error_not_an_infinity() {
        assert_eq!(eval("=1/0"), Value::Error(FormulaError::DivZero));
        assert_eq!(eval("=1E300*1E300"), Value::Error(FormulaError::Num));
    }

    #[test]
    fn an_error_propagates_through_every_operator() {
        // §4.6, the rule the whole error model rests on.
        assert_eq!(eval("=1+#N/A"), Value::Error(FormulaError::NA));
        assert_eq!(eval("=#DIV/0!&\"x\""), Value::Error(FormulaError::DivZero));
        assert_eq!(eval("=-#REF!"), Value::Error(FormulaError::Ref));
    }

    #[test]
    fn comparisons_follow_6_4_7() {
        assert_eq!(eval("=1=1"), Value::Bool(true));
        assert_eq!(eval("=1<>2"), Value::Bool(true));
        assert_eq!(eval("=\"a\"=\"A\""), Value::Bool(true)); // case-insensitive, like LO
        assert_eq!(eval("=1<\"a\""), Value::Bool(true)); // numbers sort before text
        assert_eq!(eval("=2>=2"), Value::Bool(true));
    }

    #[test]
    fn a_reference_reads_a_cell_and_a_blank_one_is_neither_zero_nor_empty_string() {
        let document = doc(&[(0, 0, CellValue::Number(6.0))], &[]);
        let mut engine = Engine::new(&document);
        let at = Address::new(0, Pos::new(5, 5));
        assert_eq!(engine.eval("=[.A1]*7", at), Value::Number(42.0));
        // §4.7: B9 holds nothing, and nothing converts to 0 and to "" alike.
        assert_eq!(engine.eval("=[.B9]+1", at), Value::Number(1.0));
        assert_eq!(engine.eval("=[.B9]=0", at), Value::Bool(true));
        assert_eq!(engine.eval("=[.B9]=\"\"", at), Value::Bool(true));
    }

    #[test]
    fn a_formula_cell_is_recalculated_rather_than_read() {
        // A1 = 2, A2 = A1*3 with a *stale* cached value of 999. Reading A2 must recompute.
        let mut document = doc(
            &[
                (0, 0, CellValue::Number(2.0)),
                (1, 0, CellValue::Number(999.0)),
            ],
            &[(1, 0, "of:=[.A1]*3")],
        );
        document.sheets[0].set_formula(Pos::new(2, 0), "of:=[.A2]+1".into());
        let mut engine = Engine::new(&document);
        assert_eq!(
            engine.value(Address::new(0, Pos::new(2, 0))),
            Value::Number(7.0)
        );
    }

    #[test]
    fn a_circular_reference_is_an_error_rather_than_a_hang() {
        let document = doc(&[], &[(0, 0, "of:=[.A2]"), (1, 0, "of:=[.A1]")]);
        let mut engine = Engine::new(&document);
        assert_eq!(
            engine.value(Address::new(0, Pos::new(0, 0))),
            Value::Error(FormulaError::Num)
        );
    }

    #[test]
    fn a_range_reduced_to_a_scalar_intersects_with_the_formulas_own_row() {
        // §6.3.3. The formula sits in row 1, so `[.A1:.A3]` resolves to A2.
        let document = doc(
            &[
                (0, 0, CellValue::Number(1.0)),
                (1, 0, CellValue::Number(2.0)),
                (2, 0, CellValue::Number(3.0)),
            ],
            &[],
        );
        let mut engine = Engine::new(&document);
        let at = Address::new(0, Pos::new(1, 4));
        assert_eq!(engine.eval("=[.A1:.A3]+0", at), Value::Number(2.0));
        // No intersection: an error, not a guess at the first cell.
        let at = Address::new(0, Pos::new(9, 9));
        assert_eq!(
            engine.eval("=[.A1:.A3]+0", at),
            Value::Error(FormulaError::Value)
        );
    }

    #[test]
    fn the_reference_operators_compute_areas() {
        let document = doc(&[], &[]);
        let engine = Engine::new(&document);
        let at = Address::new(0, Pos::new(0, 0));
        let area = |engine: &mut Engine, formula: &str| match engine
            .operand(&parse(formula).unwrap(), at)
        {
            Operand::Area(a) => Some((a.rows, a.cols)),
            _ => None,
        };
        let mut engine = engine;
        // §6.4.11: the smallest rectangle containing both ends.
        assert_eq!(area(&mut engine, "=[.B4:.B5]:[.C5]"), Some((3..5, 1..3)));
        // §6.4.12: the overlap, or #NULL! when there is none.
        assert_eq!(
            area(&mut engine, "=[.A1:.C4]![.B1:.B5]"),
            Some((0..4, 1..2))
        );
        assert_eq!(area(&mut engine, "=[.A1]![.B2]"), None);
    }

    #[test]
    fn a_reference_to_a_sheet_that_does_not_exist_is_ref() {
        let document = doc(&[], &[]);
        let mut engine = Engine::new(&document);
        assert_eq!(
            engine.eval("=[Nope.A1]", Address::new(0, Pos::new(0, 0))),
            Value::Error(FormulaError::Ref)
        );
    }

    #[test]
    fn a_formula_that_is_not_openformula_is_name_rather_than_a_panic() {
        assert_eq!(eval("=NOT(0)NOT(0)"), Value::Error(FormulaError::Name));
    }

    /// Each name lists the next one twice: 1024 references, then twice as many.
    #[test]
    fn a_list_of_references_has_a_most() {
        for (operator, names, answer) in [
            ('~', 10, Value::Number(1024.0)),
            ('~', 11, Value::Error(FormulaError::Num)),
            ('~', 60, Value::Error(FormulaError::Num)),
            ('!', 60, Value::Number(1.0)),
        ] {
            let mut document = doc(&[(0, 0, CellValue::Number(1.0))], &[]);
            for k in 0..names {
                let body = format!("n{0}{operator}n{0}", k + 1);
                document.names.insert(format!("n{k}"), body);
            }
            document
                .names
                .insert(format!("n{names}"), "[.$A$1]".to_owned());
            assert_eq!(
                Engine::new(&document).eval("=SUM(n0)", Address::new(0, Pos::new(5, 5))),
                answer,
                "{names} names with {operator}"
            );
        }
    }

    /// A rule asks what the sheet shows, stale or not.
    #[test]
    fn an_engine_over_cached_values_evaluates_no_cell() {
        let mut document = doc(&[(0, 0, CellValue::Number(1.0))], &[(1, 0, "=[.A1]+1")]);
        document.sheets[0].set(Pos::new(1, 0), CellValue::Number(7.0));
        let at = Address::new(0, Pos::new(3, 3));
        let mut shown = Engine::over_cached(&document);
        assert_eq!(shown.eval("=[.A2]*10", at), Value::Number(70.0));
        assert_eq!(
            Engine::new(&document).eval("=[.A2]*10", at),
            Value::Number(20.0)
        );
    }
}
