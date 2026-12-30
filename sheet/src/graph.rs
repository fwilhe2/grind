// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The reference index: which cells each formula reads, and its transpose — the reverse-dependency
//! questions view modes ask (`doc/view-modes.md` §4.4): is this constant referenced, does anything
//! read this cell, what is downstream of an edit.
//!
//! A forward index from one walk of the parsed formulas, and its transpose. No cycle detection,
//! ordering or incremental maintenance; the evaluator does not use it. A reference built while
//! evaluating — `OFFSET`, `INDIRECT` — is seen as the cells its arguments name. References resolve through
//! [`Engine::area`], the evaluator's own function, so the index cannot disagree with it about a
//! name, a whole column or a missing sheet.
//!
//! ponytail: built on demand and discarded, so asking per keystroke re-walks every formula.
//! Invalidating only what is downstream of an edit needs an owner with a lifetime.

use grind_core::{tr, tr_n};
use std::collections::{BTreeMap, BTreeSet};

use crate::formula::eval::{
    Address, Area, Cuboid, Engine, Operand, bounding, cuboid_of, intersect,
};
use crate::formula::lex::Op;
use crate::formula::parse::{Expr, parse};
use crate::formula::value::FormulaError;
use crate::model::{Document, Pos};

/// How deep a chain of named expressions may nest before the walk gives up.
const MAX_NAME_DEPTH: usize = 64;

/// How many `(cell, formula reading it)` pairs the reverse index holds. `=SUM([.A:.A])` in a
/// thousand columns is a million pairs alone; past this the index stops and says so
/// ([`RefIndex::truncated`]).
pub(crate) const MAX_EDGES: usize = 1 << 20;

/// How many cells a formula's area may cover and still be indexed cell by cell. A wider one, as
/// `=SUM([.B2:.B1048576])`, is kept whole and asked whether it holds a cell: indexing a million
/// empty cells took a second for each such formula.
const WIDE: u64 = 1 << 12;

/// Which cells every formula in a document reads, and which formulas read every cell — valid only
/// for the document it was built from.
#[derive(Clone, Debug, Default)]
pub struct RefIndex {
    /// Every formula cell that reads anything → the areas it reads, deduplicated, in the
    /// order they appear in the formula.
    reads: BTreeMap<Address, Vec<Area>>,
    /// Every cell read by at least one formula → the formula cells reading it, in address
    /// order.
    read_by: BTreeMap<Address, Vec<Address>>,
    /// The areas wider than [`WIDE`], each with the formula cell reading it, in address order of
    /// the reader: `read_by` for every cell they hold.
    read_by_wide: Vec<(Area, Address)>,
    /// How many distinct formulas read each cell on its own — through a single-cell reference
    /// rather than a range ([`RefIndex::singled_out_by`], `doc/view-modes.md` §4.2).
    read_singly: BTreeMap<Address, usize>,
    /// Every cell a conditional-format rule's condition reads at a cell it covers
    /// (`doc/conditional-format.md` §2), apart from `read_by` since a rule is not a formula cell.
    read_by_rules: BTreeMap<Address, Vec<Reader>>,
    /// Every cell that decides what another accepts ([`crate::validation`]).
    read_by_validations: BTreeMap<Address, Vec<Reader>>,
    /// Every cell a chart's series, labels or categories read.
    read_by_charts: BTreeMap<Address, Vec<Reader>>,
    /// Every formula cell calling `OFFSET` or `INDIRECT`, which read cells only evaluation knows.
    evaluated: BTreeSet<Address>,
    /// Every formula cell → what it names that resolves to nothing, as a formula bar shows it.
    broken: BTreeMap<Address, Vec<String>>,
    truncated: bool,
}

impl RefIndex {
    /// Walk every formula in the document and index what it reads.
    #[must_use]
    pub fn build(doc: &Document) -> Self {
        Self::up_to(doc, MAX_EDGES)
    }

    /// [`RefIndex::build`], stopping at `limit` rather than [`MAX_EDGES`].
    fn up_to(doc: &Document, limit: usize) -> Self {
        let engine = Engine::new(doc);
        let mut index = RefIndex::default();
        let mut edges = 0usize;
        for (sheet, cells) in doc.sheets.iter().enumerate() {
            for (pos, formula) in cells.formulas() {
                let at = Address::new(sheet, pos);
                let Ok(expr) = parse(formula) else {
                    // A formula that will not parse reads nothing nameable; the evaluator answers
                    // `#NAME?` for it.
                    continue;
                };
                let mut walk = Reads::new(doc, &engine, at);
                walk.collect(&expr, 0);
                let Reads {
                    areas,
                    broken,
                    evaluated,
                    ..
                } = walk;
                if evaluated {
                    index.evaluated.insert(at);
                }
                if !broken.is_empty() {
                    index.broken.insert(at, broken);
                }
                if areas.is_empty() {
                    continue;
                }
                for area in &areas {
                    if area.rows.len() == 1 && area.cols.len() == 1 {
                        // Areas are deduplicated per formula, so this counts formulas:
                        // `=[.C2]+[.C2]` is one reader.
                        for cell in area.cells() {
                            *index.read_singly.entry(cell).or_default() += 1;
                        }
                    }
                    if u64::from(area.rows.end - area.rows.start)
                        * u64::from(area.cols.end - area.cols.start)
                        > WIDE
                    {
                        index.read_by_wide.push((area.clone(), at));
                        edges += 1;
                        continue;
                    }
                    for cell in area.cells() {
                        if edges >= limit {
                            index.truncated = true;
                            break;
                        }
                        let readers = index.read_by.entry(cell).or_default();
                        // One formula's areas are appended together, so a cell it reads twice
                        // already has `at` last.
                        if readers.last() != Some(&at) {
                            readers.push(at);
                            edges += 1;
                        }
                    }
                    if index.truncated {
                        break;
                    }
                }
                index.reads.insert(at, areas);
            }
            // What each rule reads, moved to every cell it covers: a relative `[.$E5]` reads a
            // different row on each.
            for (number, rule) in cells.rules().iter().enumerate() {
                let reader = Reader { sheet, number };
                let Ok(expr) = parse(&rule.condition) else {
                    continue;
                };
                for (start, end) in &rule.ranges {
                    for row in start.row..=end.row {
                        for col in start.col..=end.col {
                            if edges >= limit {
                                index.truncated = true;
                                return index;
                            }
                            let pos = crate::model::Pos::new(row, col);
                            let moved = crate::formula::shift::shift(
                                &expr,
                                i64::from(row) - i64::from(rule.base.row),
                                i64::from(col) - i64::from(rule.base.col),
                            );
                            let mut walk = Reads::new(doc, &engine, Address::new(sheet, pos));
                            walk.collect(&moved, 0);
                            for cell in walk.areas.iter().flat_map(Area::cells) {
                                let rules = index.read_by_rules.entry(cell).or_default();
                                if !rules.contains(&reader) {
                                    rules.push(reader);
                                    edges += 1;
                                }
                            }
                            edges += 1;
                        }
                    }
                }
            }
            for (number, rule) in cells.validations().iter().enumerate() {
                let reader = Reader { sheet, number };
                for expr in rule.accepts.formulas().filter_map(|f| parse(f).ok()) {
                    // A list is mostly the same cells wherever it is offered.
                    let fixed = crate::formula::shift::shift(&expr, 1, 1) == expr;
                    let cells = (rule.ranges.iter()).flat_map(|(start, end)| {
                        let cols = start.col..=end.col;
                        (start.row..=end.row)
                            .flat_map(move |row| cols.clone().map(move |col| Pos::new(row, col)))
                    });
                    for pos in cells.take(if fixed { 1 } else { usize::MAX }) {
                        if edges >= limit {
                            index.truncated = true;
                            return index;
                        }
                        let moved = crate::formula::shift::shift(
                            &expr,
                            i64::from(pos.row) - i64::from(rule.base.row),
                            i64::from(pos.col) - i64::from(rule.base.col),
                        );
                        let mut walk = Reads::new(doc, &engine, Address::new(sheet, pos));
                        walk.collect(&moved, 0);
                        for cell in walk.areas.iter().flat_map(Area::cells) {
                            let readers = index.read_by_validations.entry(cell).or_default();
                            if !readers.contains(&reader) {
                                readers.push(reader);
                                edges += 1;
                            }
                        }
                        edges += 1;
                    }
                }
            }
            for (number, chart) in cells.charts().iter().enumerate() {
                let reader = Reader { sheet, number };
                let ranges = chart.series.iter().flat_map(|series| {
                    std::iter::once(&series.values).chain(series.label.as_ref())
                });
                for range in chart.categories.iter().chain(ranges) {
                    let Ok(expr) = parse(&format!("[{range}]")) else {
                        continue;
                    };
                    let origin = Address::new(sheet, Pos::new(0, 0));
                    let places = Reads::new(doc, &engine, origin).area_of(&expr, 0);
                    for area in places.unwrap_or_default() {
                        for cell in area.cells() {
                            if edges >= limit {
                                index.truncated = true;
                                return index;
                            }
                            let charts = index.read_by_charts.entry(cell).or_default();
                            if !charts.contains(&reader) {
                                charts.push(reader);
                                edges += 1;
                            }
                        }
                    }
                }
            }
        }
        index
    }

    /// The areas the formula in `at` reads; empty for no formula, a formula reading nothing
    /// (`=1+1`), or one that will not parse.
    pub fn reads(&self, at: Address) -> &[Area] {
        self.reads.get(&at).map_or(&[], Vec::as_slice)
    }

    /// The formula cells that read `at`, in address order.
    pub(crate) fn dependents(&self, at: Address) -> Vec<Address> {
        let mut readers = self.read_by.get(&at).cloned().unwrap_or_default();
        let wide = self.read_by_wide.iter().filter(|(area, _)| area.holds(at));
        readers.extend(wide.map(|(_, reader)| *reader));
        readers.sort_unstable();
        readers.dedup();
        readers
    }

    /// Whether any formula, conditional-format rule or validation reads this cell.
    #[must_use]
    pub fn is_referenced(&self, at: Address) -> bool {
        self.read_by.contains_key(&at)
            || self.read_by_rules.contains_key(&at)
            || self.read_by_validations.contains_key(&at)
            || self.read_by_wide.iter().any(|(area, _)| area.holds(at))
    }

    /// Whether a conditional-format rule reads this cell at some cell it covers.
    #[must_use]
    pub fn read_by_a_rule(&self, at: Address) -> bool {
        self.read_by_rules.contains_key(&at)
    }

    /// How many distinct formulas single this cell out — read it through a one-cell reference
    /// rather than a range. §4.2's "a lone `0.2` that three formulas multiply by" needs both
    /// halves: counting range coverage flagged every value under a `SUM`, and counting any single
    /// reader flagged every value read by the formula beside it. A parameter is read from several
    /// places.
    #[must_use]
    pub fn singled_out_by(&self, at: Address) -> usize {
        self.read_singly.get(&at).copied().unwrap_or(0)
    }

    /// What the formula in `at` names that resolves to nothing.
    #[must_use]
    pub fn broken(&self, at: Address) -> &[String] {
        self.broken.get(&at).map_or(&[], Vec::as_slice)
    }

    /// Every formula cell that reads something, in address order.
    pub(crate) fn formula_cells(&self) -> impl Iterator<Item = Address> + '_ {
        self.reads.keys().copied()
    }

    /// Whether the reverse index hit `MAX_EDGES` and stopped; past it
    /// [`RefIndex::is_referenced`] can be false for a cell that is read.
    #[must_use]
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// What `at` reads and what reads it, each `depth` levels deep (at least one).
    #[must_use]
    pub fn dependencies(&self, at: Address, depth: usize) -> Dependencies {
        let mut walk = Walk {
            index: self,
            entries: 0,
            incomplete: Vec::new(),
        };
        let depth = depth.max(1);
        let reads = walk.reads(at, depth, &mut vec![at]);
        let read_by = walk.read_by(at, depth, &mut vec![at]);
        if !self.evaluated.is_empty() {
            walk.incomplete
                .push(Incomplete::EvaluatedElsewhere(self.evaluated.len()));
        }
        if self.truncated {
            walk.incomplete.push(Incomplete::IndexFull);
        }
        Dependencies {
            broken: self.broken(at).to_vec(),
            reads,
            read_by,
            rules: self.read_by_rules.get(&at).cloned().unwrap_or_default(),
            validations: (self.read_by_validations.get(&at).cloned()).unwrap_or_default(),
            charts: self.read_by_charts.get(&at).cloned().unwrap_or_default(),
            incomplete: walk.incomplete,
        }
    }
}

/// How many entries one answer holds before it stops and says so ([`Incomplete::Cut`]).
pub(crate) const MAX_ENTRIES: usize = 10_000;

/// What one cell reads and what reads it, as two trees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependencies {
    pub reads: Vec<Entry>,
    /// What the cell's formula names that resolves to nothing: `#REF!`, a sheet that does not
    /// exist, a name nobody defined.
    pub broken: Vec<String>,
    pub read_by: Vec<Entry>,
    /// The conditional-format rules that read the cell at some cell they cover.
    pub rules: Vec<Reader>,
    /// The validations, by their place in [`crate::Sheet::validations`], that ask the cell what
    /// another accepts.
    pub validations: Vec<Reader>,
    /// The charts that draw from the cell.
    pub charts: Vec<Reader>,
    /// Why cells may be missing; empty when the answer is complete.
    pub incomplete: Vec<Incomplete>,
}

/// One cell or range in a trace, and the next level below it as far as it was asked for. Under
/// *Reads* a range opens to the formula cells in it that read something, a cell to what it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub area: Area,
    /// The entry holds a cell already on its path, so it is not followed.
    pub closes_cycle: bool,
    pub next: Vec<Entry>,
    /// Under *Reads*, once a formula cell is opened: what it names that resolves to nothing.
    pub broken: Vec<String>,
}

/// A rule or a chart that reads a cell: its sheet, and its place in that sheet's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reader {
    pub sheet: usize,
    pub number: usize,
}

/// Why a [`Dependencies`] may leave cells out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incomplete {
    /// This formula, among those traced, calls `OFFSET` or `INDIRECT`.
    Evaluated(Address),
    /// So many formulas in the document do, and any of them may read the cell.
    EvaluatedElsewhere(usize),
    /// The index stopped at `MAX_EDGES`.
    IndexFull,
    /// The answer stopped at `MAX_ENTRIES`.
    Cut,
}

/// How a trace marks one area on the grid: under *Reads* or *Read by*, and one level from the
/// traced cell or further.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub reads: bool,
    pub direct: bool,
}

impl Mark {
    /// The mark a cell gets among `marks`: a direct one over an indirect one, *Reads* over *Read
    /// by* where a cycle puts a cell under both.
    #[must_use]
    pub fn at(marks: &[(Area, Mark)], at: Address) -> Option<Mark> {
        marks
            .iter()
            .filter(|(area, _)| area.holds(at))
            .map(|(_, mark)| *mark)
            .max_by_key(|mark| (mark.direct, mark.reads))
    }
}

/// Which part of a trace's list a [`Line`] is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Reads,
    ReadBy,
    /// Why the answer may leave cells out.
    Incomplete,
}

impl Section {
    /// In the order a trace lists them.
    pub const ALL: [Section; 3] = [Section::Reads, Section::ReadBy, Section::Incomplete];

    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Section::Reads => tr!("Reads"),
            Section::ReadBy => tr!("Read by"),
            Section::Incomplete => tr!("Possibly incomplete"),
        }
    }
}

/// What a [`Line`] lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listed {
    /// A cell, and what it shows.
    Cell(String),
    Range,
    /// An entry holding a cell already on its path, not followed.
    Cycle,
    /// A reference or name that resolves to nothing, as written.
    Broken,
    /// A conditional-format rule, by its sheet and place there.
    Rule(Reader),
    /// What some cells accept, by its sheet and place there.
    Validation(Reader),
    Chart(Reader),
    /// A reason the answer may be incomplete, as a sentence.
    Reason,
}

/// One line of a trace's list, in the order every client shows them: *Reads*, then *Read by*
/// with the rules and charts after the cells, then the reasons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub section: Section,
    /// Levels below the section's own entries.
    pub depth: usize,
    /// The place as a user reads it, the reference that resolves to nothing, or the reason.
    pub place: String,
    pub listed: Listed,
    /// The cell choosing the line goes to.
    pub go: Option<Address>,
}

impl Line {
    /// The line in two columns: what is listed, and what there is to say about it.
    #[must_use]
    pub fn columns(&self) -> (String, String) {
        let place = self.place.clone();
        match &self.listed {
            Listed::Cell(shown) => (place, shown.clone()),
            Listed::Range => (place, tr!("a range").to_owned()),
            Listed::Cycle => (place, tr!("closes a cycle").to_owned()),
            Listed::Broken => (place, tr!("refers to nothing").to_owned()),
            Listed::Rule(rule) => (tr!("Conditional format {n}", n = rule.number + 1), place),
            Listed::Validation(rule) => (tr!("Validation {n}", n = rule.number + 1), place),
            Listed::Chart(chart) => (tr!("Chart {n}", n = chart.number + 1), place),
            Listed::Reason => (String::new(), place),
        }
    }

    /// The line as one string, without its indentation.
    #[must_use]
    pub fn label(&self) -> String {
        let place = &self.place;
        match &self.listed {
            Listed::Cell(_) | Listed::Cycle | Listed::Broken => {
                let (place, says) = self.columns();
                format!("{place}  {says}")
            }
            Listed::Range | Listed::Reason => place.clone(),
            Listed::Rule(rule) => tr!(
                "Conditional format {n} on {place}",
                n = rule.number + 1,
                place = place
            ),
            Listed::Validation(rule) => tr!(
                "Validation {n} on {place}",
                n = rule.number + 1,
                place = place
            ),
            Listed::Chart(chart) => {
                tr!("Chart {n} on {place}", n = chart.number + 1, place = place)
            }
        }
    }

    /// The address choosing the line goes to, when it goes anywhere.
    #[must_use]
    pub fn goes_to(&self) -> Option<&str> {
        self.go.map(|_| self.place.as_str())
    }
}

impl Dependencies {
    /// Every area the trace marks on `sheet`, the further levels first so a client drawing them
    /// in order draws a direct mark over an indirect one.
    #[must_use]
    pub fn marks(&self, sheet: usize) -> Vec<(Area, Mark)> {
        fn walk(
            entries: &[Entry],
            sheet: usize,
            reads: bool,
            direct: bool,
            out: &mut Vec<(Area, Mark)>,
        ) {
            for entry in entries {
                walk(&entry.next, sheet, reads, false, out);
                if entry.area.sheet == sheet {
                    out.push((entry.area.clone(), Mark { reads, direct }));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.reads, sheet, true, true, &mut out);
        walk(&self.read_by, sheet, false, true, &mut out);
        out
    }

    /// The trace as the lines of a list, each cell with what it shows.
    pub fn lines(&self, app: &crate::App) -> crate::Result<Vec<Line>> {
        fn entries(
            app: &crate::App,
            section: Section,
            level: &[Entry],
            broken: &[String],
            depth: usize,
            out: &mut Vec<Line>,
        ) -> crate::Result<()> {
            for entry in level {
                let area = &entry.area;
                let listed = match (entry.closes_cycle, area.single()) {
                    (true, _) => Listed::Cycle,
                    (false, None) => Listed::Range,
                    (false, Some(cell)) => Listed::Cell(
                        app.get_viewport(cell.sheet, area.rows.clone(), area.cols.clone())?
                            .text(cell.pos.row, cell.pos.col)
                            .unwrap_or_default()
                            .to_owned(),
                    ),
                };
                out.push(Line {
                    section,
                    depth,
                    place: crate::a1::area(app, area)?,
                    listed,
                    go: Some(Address::new(
                        area.sheet,
                        Pos::new(area.rows.start, area.cols.start),
                    )),
                });
                entries(app, section, &entry.next, &entry.broken, depth + 1, out)?;
            }
            out.extend(broken.iter().map(|name| Line {
                section,
                depth,
                place: name.clone(),
                listed: Listed::Broken,
                go: None,
            }));
            Ok(())
        }
        let mut out = Vec::new();
        entries(app, Section::Reads, &self.reads, &self.broken, 0, &mut out)?;
        entries(app, Section::ReadBy, &self.read_by, &[], 0, &mut out)?;
        let reader = |listed: Listed, reader: &Reader| -> crate::Result<Line> {
            Ok(Line {
                section: Section::ReadBy,
                depth: 0,
                place: app.sheet_name(reader.sheet)?,
                listed,
                go: None,
            })
        };
        for rule in &self.rules {
            out.push(reader(Listed::Rule(*rule), rule)?);
        }
        for rule in &self.validations {
            out.push(reader(Listed::Validation(*rule), rule)?);
        }
        for chart in &self.charts {
            out.push(reader(Listed::Chart(*chart), chart)?);
        }
        for reason in &self.incomplete {
            out.push(Line {
                section: Section::Incomplete,
                depth: 0,
                place: reason.says(app)?,
                listed: Listed::Reason,
                go: None,
            });
        }
        Ok(out)
    }
}

impl Incomplete {
    /// The reason as a sentence, for any client to show.
    pub fn says(&self, app: &crate::App) -> crate::Result<String> {
        Ok(match self {
            Incomplete::Evaluated(at) => tr!(
                "{cell} calls OFFSET or INDIRECT, which read cells only calculating knows",
                cell = crate::a1::format(Some(&app.sheet_name(at.sheet)?), at.pos)
            ),
            Incomplete::EvaluatedElsewhere(count) => {
                tr_n!(
                    "{count} formula calls OFFSET or INDIRECT and may read this cell too",
                    "{count} formulas call OFFSET or INDIRECT and may read this cell too",
                    *count
                )
            }
            Incomplete::IndexFull => {
                tr!("the document has too many references to list them all").to_owned()
            }
            Incomplete::Cut => tr!("the list stops here; ask for fewer levels").to_owned(),
        })
    }
}

struct Walk<'a> {
    index: &'a RefIndex,
    entries: usize,
    incomplete: Vec<Incomplete>,
}

impl Walk<'_> {
    fn reads(&mut self, at: Address, depth: usize, path: &mut Vec<Address>) -> Vec<Entry> {
        if self.index.evaluated.contains(&at)
            && !self.incomplete.contains(&Incomplete::Evaluated(at))
        {
            self.incomplete.push(Incomplete::Evaluated(at));
        }
        let areas = self.index.reads(at).to_vec();
        self.entries(areas, depth, path, true, Self::open)
    }

    /// What an entry under *Reads* opens to.
    fn open(&mut self, area: &Area, depth: usize, path: &mut Vec<Address>) -> Vec<Entry> {
        if let Some(cell) = area.single() {
            return self.reads(cell, depth, path);
        }
        let first = Address::new(area.sheet, Pos::new(area.rows.start, 0));
        let past = Address::new(area.sheet, Pos::new(area.rows.end, 0));
        let inside: Vec<Area> = self
            .index
            .reads
            .range(first..past)
            .map(|(cell, _)| *cell)
            .filter(|cell| area.cols.contains(&cell.pos.col))
            .map(Area::of)
            .collect();
        self.entries(inside, depth, path, true, Self::open)
    }

    fn read_by(&mut self, at: Address, depth: usize, path: &mut Vec<Address>) -> Vec<Entry> {
        let areas = self
            .index
            .dependents(at)
            .into_iter()
            .map(Area::of)
            .collect();
        self.entries(areas, depth, path, false, |walk, area, depth, path| {
            area.single()
                .map_or_else(Vec::new, |cell| walk.read_by(cell, depth, path))
        })
    }

    fn entries(
        &mut self,
        areas: Vec<Area>,
        depth: usize,
        path: &mut Vec<Address>,
        reading: bool,
        open: fn(&mut Self, &Area, usize, &mut Vec<Address>) -> Vec<Entry>,
    ) -> Vec<Entry> {
        let mut out = Vec::new();
        for area in areas {
            if self.entries >= MAX_ENTRIES {
                if !self.incomplete.contains(&Incomplete::Cut) {
                    self.incomplete.push(Incomplete::Cut);
                }
                break;
            }
            self.entries += 1;
            let closes_cycle = path.iter().any(|cell| area.holds(*cell));
            let opened = !closes_cycle && depth > 1;
            let broken = match area.single() {
                Some(cell) if opened && reading => self.index.broken(cell).to_vec(),
                _ => Vec::new(),
            };
            let next = if opened {
                let single = area.single();
                path.extend(single);
                let next = open(self, &area, depth - 1, path);
                if single.is_some() {
                    path.pop();
                }
                next
            } else {
                Vec::new()
            };
            out.push(Entry {
                area,
                closes_cycle,
                next,
                broken,
            });
        }
        out
    }
}

/// Functions whose result depends on more than the cells their arguments name: the clock, chance,
/// a reference made while evaluating, and which rows are hidden.
const ALWAYS: [&str; 8] = [
    "NOW",
    "TODAY",
    "RAND",
    "RANDBETWEEN",
    "OFFSET",
    "INDIRECT",
    "SUBTOTAL",
    "COM.MICROSOFT.AGGREGATE",
];

/// What the formula in one cell reads, for deciding when to calculate it again.
pub(crate) struct Read {
    pub areas: Vec<Area>,
    /// `areas` is not all of it, so it is calculated whatever changed.
    pub always: bool,
    /// It reads a whole row or column, and so depends on how far the sheet goes.
    pub open: bool,
}

/// What `formula` in `at` reads, `engine` being one over `doc`.
pub(crate) fn read<'d>(doc: &'d Document, engine: &Engine<'d>, at: Address, formula: &str) -> Read {
    let mut walk = Reads::new(doc, engine, at);
    // One that does not parse is an error whatever the cells hold.
    if let Ok(expr) = parse(formula) {
        walk.collect(&expr, 0);
    }
    Read {
        areas: walk.areas,
        always: walk.always,
        open: walk.open,
    }
}

/// One walk over what is read at one cell: a formula's expression, a rule's condition or a chart's
/// range, and the names they go through, each name once.
struct Reads<'w, 'd> {
    doc: &'d Document,
    engine: &'w Engine<'d>,
    at: Address,
    /// The areas read, deduplicated.
    areas: Vec<Area>,
    /// What resolves to nothing, as a formula bar shows it.
    broken: Vec<String>,
    /// Whether it calls a function that builds its reference while evaluating.
    evaluated: bool,
    /// Whether it may come to something else with every cell in `areas` as it was ([`Read`]).
    always: bool,
    /// Whether it reads a whole row or column.
    open: bool,
    /// The names whose bodies were read.
    read: BTreeSet<String>,
    /// The areas each name denotes, `None` when it denotes none or is still being read.
    places: BTreeMap<String, Option<Vec<Area>>>,
}

impl<'w, 'd> Reads<'w, 'd> {
    fn new(doc: &'d Document, engine: &'w Engine<'d>, at: Address) -> Self {
        Reads {
            doc,
            engine,
            at,
            areas: Vec::new(),
            broken: Vec::new(),
            evaluated: false,
            always: false,
            open: false,
            read: BTreeSet::new(),
            places: BTreeMap::new(),
        }
    }

    /// Collect what `expr` reads, `depth` names in. A reference subtree is taken whole
    /// ([`Reads::area_of`]), so `[.A1]:[.B2]` is the rectangle it denotes.
    fn collect(&mut self, expr: &Expr, depth: usize) {
        if let Some(areas) = self.area_of(expr, depth) {
            add(&mut self.areas, areas);
            return;
        }
        match expr {
            Expr::Call { name, args } => {
                let is = |names: &[&str]| names.iter().any(|n| name.eq_ignore_ascii_case(n));
                self.evaluated |= is(&["OFFSET", "INDIRECT"]);
                self.always |= is(&ALWAYS)
                    // A summed range of another size is read as far as the tested one goes.
                    || (is(&["SUMIF", "AVERAGEIF"])
                        && args.len() > 2
                        && !self.same_size(&args[0], &args[2], depth));
                for arg in args {
                    self.collect(arg, depth);
                }
            }
            Expr::Array(rows) => {
                for element in rows.iter().flatten() {
                    self.collect(element, depth);
                }
            }
            Expr::Prefix(_, inner) | Expr::Postfix(_, inner) | Expr::Paren(inner) => {
                self.collect(inner, depth);
            }
            Expr::Binary(op, lhs, rhs) => {
                // `[.A1]:INDEX(…)` reads the cells between, which only evaluating finds.
                self.always |= *op == Op::Range;
                self.collect(lhs, depth);
                self.collect(rhs, depth);
            }
            // A name that is not a plain reference denotes no place; its body reads the cells,
            // evaluated at the using cell (§5.11).
            Expr::Name(name) if depth < MAX_NAME_DEPTH => match self.doc.name(name) {
                Some(expression) => {
                    if self.read.insert(name.to_lowercase())
                        && let Ok(parsed) = parse(expression)
                    {
                        self.collect(&parsed, depth + 1);
                    }
                }
                None => add(&mut self.broken, [name.clone()]),
            },
            Expr::Ref(reference) => {
                let text = crate::formula::display::reference_text(reference);
                add(&mut self.broken, [text]);
            }
            Expr::Error(FormulaError::Ref) => {
                add(&mut self.broken, [FormulaError::Ref.to_string()]);
            }
            Expr::Name(_) => self.always = true,
            Expr::Number(_) | Expr::Text(_) | Expr::Error(_) | Expr::Empty => {}
        }
    }

    /// Whether both expressions are one rectangle each, as wide and as high as the other.
    fn same_size(&mut self, a: &Expr, b: &Expr, depth: usize) -> bool {
        let mut size = |expr| match self.area_of(expr, depth).as_deref() {
            Some([area]) => Some((area.rows.len(), area.cols.len())),
            _ => None,
        };
        size(a).is_some_and(|a| size(b) == Some(a))
    }

    /// The areas a reference-valued expression denotes, when it is one — one per sheet a cuboid
    /// spans. The reference operators do not read their operands: §6.4.11's `[.A1]:[.B2]` reads
    /// the whole rectangle, B1 and A2 included, and §6.4.12's `!` only the overlap.
    fn area_of(&mut self, expr: &Expr, depth: usize) -> Option<Vec<Area>> {
        match expr {
            Expr::Ref(reference) => {
                let ends = std::iter::once(&reference.start).chain(&reference.end);
                self.open |= ends.into_iter().any(|c| c.row.is_none() || c.col.is_none());
                self.engine.reference(reference, self.at)?.layers()
            }
            Expr::Paren(inner) => self.area_of(inner, depth),
            Expr::Name(name) if depth < MAX_NAME_DEPTH => {
                let key = name.to_lowercase();
                if let Some(places) = self.places.get(&key) {
                    return places.clone();
                }
                let body = parse(self.doc.name(name)?).ok()?;
                self.places.insert(key.clone(), None);
                let places = self.area_of(&body, depth + 1);
                self.places.insert(key, places.clone());
                places
            }
            Expr::Binary(Op::Range, lhs, rhs) => {
                let (from, to) = (self.hull(lhs, depth)?, self.hull(rhs, depth)?);
                bounding(&from, &to).layers()
            }
            Expr::Binary(Op::Intersect, lhs, rhs) => {
                let a = self.area_of(lhs, depth)?;
                let b = self.area_of(rhs, depth)?;
                let both: Vec<Area> = a
                    .iter()
                    .flat_map(|a| b.iter().filter_map(|b| intersect(a, b)))
                    .collect();
                (!both.is_empty()).then_some(both)
            }
            Expr::Binary(Op::Union, lhs, rhs) => {
                let mut areas = self.area_of(lhs, depth)?;
                add(&mut areas, self.area_of(rhs, depth)?);
                Some(areas)
            }
            _ => None,
        }
    }

    /// The smallest cuboid around the areas `expr` denotes: one end of the `:` operator.
    fn hull(&mut self, expr: &Expr, depth: usize) -> Option<Cuboid> {
        self.area_of(expr, depth)?
            .into_iter()
            .map(cuboid_of)
            .reduce(|a, b| match bounding(&a, &b) {
                Operand::Area(area) => cuboid_of(area),
                Operand::Cuboid(cuboid) => cuboid,
                Operand::Value(_) | Operand::Array(_) | Operand::List(_) => a,
            })
    }
}

/// Append each of `more` that `to` does not hold yet.
fn add<T: PartialEq>(to: &mut Vec<T>, more: impl IntoIterator<Item = T>) {
    for item in more {
        if !to.contains(&item) {
            to.push(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CellValue, Pos, Sheet};

    /// One sheet's cells: row, column, and either a literal number or a formula.
    type Cells<'a> = &'a [(u32, u32, &'a str)];

    /// A document of literals and formulas, one or two sheets.
    fn doc(sheets: &[(&str, Cells<'_>)], names: &[(&str, &str)]) -> Document {
        let mut document = Document {
            sheets: Vec::new(),
            ..Default::default()
        };
        for (name, cells) in sheets {
            let mut sheet = Sheet::new(*name);
            for (row, col, text) in *cells {
                let pos = Pos::new(*row, *col);
                if text.starts_with('=') {
                    sheet.set(pos, CellValue::Number(0.0));
                    sheet.set_formula(pos, (*text).to_owned());
                } else {
                    sheet.set(pos, CellValue::Number(text.parse().unwrap()));
                }
            }
            document.sheets.push(sheet);
        }
        for (name, expression) in names {
            document
                .names
                .insert(name.to_lowercase(), (*expression).to_owned());
        }
        document
    }

    /// `at(0, "A3")`, without an `App` for `a1::parse` to resolve against.
    fn at(sheet: usize, cell: &str) -> Address {
        let split = cell.find(|c: char| c.is_ascii_digit()).unwrap();
        let col = cell[..split]
            .bytes()
            .fold(0u32, |n, b| n * 26 + u32::from(b - b'A') + 1);
        Address::new(
            sheet,
            Pos::new(cell[split..].parse::<u32>().unwrap() - 1, col - 1),
        )
    }

    /// Which cells an address reads, as sorted `Sheet!A1` strings.
    fn reads(index: &RefIndex, cell: Address) -> Vec<String> {
        let mut cells: Vec<String> = index
            .reads(cell)
            .iter()
            .flat_map(Area::cells)
            .map(|a| format!("{}!{}", a.sheet, crate::a1::format(None, a.pos)))
            .collect();
        cells.sort();
        cells.dedup();
        cells
    }

    #[test]
    fn a_line_says_what_it_lists_and_where_it_goes() {
        let line = |listed, go| Line {
            section: Section::Reads,
            depth: 0,
            place: "Sheet1.A1".to_owned(),
            listed,
            go,
        };
        let here = Some(Address::new(0, Pos::new(0, 0)));
        let cell = line(Listed::Cell("7".to_owned()), here);
        assert_eq!(cell.label(), "Sheet1.A1  7");
        assert_eq!(cell.goes_to(), Some("Sheet1.A1"));
        let broken = line(Listed::Broken, None);
        assert_eq!(broken.label(), "Sheet1.A1  refers to nothing");
        assert_eq!(broken.goes_to(), None);
        let chart = line(
            Listed::Chart(Reader {
                sheet: 0,
                number: 0,
            }),
            None,
        );
        assert_eq!(chart.label(), "Chart 1 on Sheet1.A1");
        assert_eq!(
            chart.columns(),
            ("Chart 1".to_owned(), "Sheet1.A1".to_owned())
        );
    }

    #[test]
    fn a_formula_reads_the_cells_its_references_name() {
        let d = doc(
            &[(
                "Sheet1",
                &[(0, 0, "1"), (1, 0, "2"), (2, 0, "=[.A1]+[.A2]")],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        assert_eq!(reads(&index, at(0, "A3")), ["0!A1", "0!A2"]);
        assert!(index.is_referenced(at(0, "A1")));
        assert!(!index.is_referenced(at(0, "A3")));
        assert_eq!(index.dependents(at(0, "A1")), [at(0, "A3")]);
    }

    #[test]
    fn a_range_is_every_cell_in_it_and_a_function_argument_counts() {
        let d = doc(
            &[(
                "Sheet1",
                &[
                    (0, 0, "1"),
                    (1, 0, "2"),
                    (2, 0, "3"),
                    (3, 0, "=SUM([.A1:.A3])"),
                ],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        assert_eq!(reads(&index, at(0, "A4")), ["0!A1", "0!A2", "0!A3"]);
    }

    #[test]
    fn the_range_operator_reads_the_rectangle_rather_than_its_corners() {
        // §6.4.11: B1 and A2 appear nowhere in the text and are read all the same.
        let d = doc(
            &[(
                "Sheet1",
                &[
                    (0, 0, "1"),
                    (0, 1, "2"),
                    (1, 0, "3"),
                    (1, 1, "4"),
                    (4, 4, "=SUM([.A1]:[.B2])"),
                ],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        assert_eq!(reads(&index, at(0, "E5")), ["0!A1", "0!A2", "0!B1", "0!B2"]);
    }

    #[test]
    fn the_intersection_operator_reads_only_the_overlap() {
        // §6.4.12: reading either operand whole would report cells the formula never touches.
        let d = doc(
            &[(
                "Sheet1",
                &[
                    (0, 0, "1"),
                    (0, 1, "2"),
                    (1, 0, "3"),
                    (1, 1, "4"),
                    (4, 4, "=[.A1:.B2]![.B1:.B9]"),
                ],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        assert_eq!(reads(&index, at(0, "E5")), ["0!B1", "0!B2"]);
    }

    #[test]
    fn a_name_is_resolved_and_both_kinds_of_name_are_walked() {
        let d = doc(
            &[(
                "Sheet1",
                &[(0, 0, "1"), (1, 0, "2"), (5, 0, "=rate+doubled")],
            )],
            &[("rate", "[.A1]"), ("doubled", "[.A2]*2")],
        );
        let index = RefIndex::build(&d);
        // A plain reference and a computed name alike end at the cells they read.
        assert_eq!(reads(&index, at(0, "A6")), ["0!A1", "0!A2"]);
    }

    #[test]
    fn a_name_defined_in_terms_of_itself_terminates() {
        let d = doc(&[("Sheet1", &[(0, 0, "=loop")])], &[("loop", "loop+1")]);
        let index = RefIndex::build(&d);
        assert!(
            reads(&index, at(0, "A1")).is_empty(),
            "{:?}",
            reads(&index, at(0, "A1"))
        );
    }

    #[test]
    fn a_cross_sheet_reference_is_indexed_on_the_sheet_it_names() {
        let d = doc(
            &[
                ("Sheet1", &[(0, 0, "=[Rates.A1]*2")]),
                ("Rates", &[(0, 0, "7")]),
            ],
            &[],
        );
        let index = RefIndex::build(&d);
        assert_eq!(reads(&index, at(0, "A1")), ["1!A1"]);
        assert_eq!(index.dependents(at(1, "A1")), [at(0, "A1")]);
    }

    #[test]
    fn a_whole_column_reference_stops_at_what_the_sheet_uses() {
        // The evaluator bounds the open axis by `cell_extent`, and so does the index, through
        // `Engine::area`.
        let d = doc(
            &[(
                "Sheet1",
                &[(0, 0, "1"), (1, 0, "2"), (0, 1, "=SUM([.A:.A])")],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        assert_eq!(reads(&index, at(0, "B1")), ["0!A1", "0!A2"]);
    }

    #[test]
    fn a_formula_that_reads_nothing_and_one_that_does_not_parse_index_nothing() {
        let d = doc(&[("Sheet1", &[(0, 0, "=1+1"), (1, 0, "={1;2}")])], &[]);
        let index = RefIndex::build(&d);
        assert!(
            index.reads(at(0, "A1")).is_empty(),
            "{:?}",
            index.reads(at(0, "A1"))
        );
        assert!(
            index.reads(at(0, "A2")).is_empty(),
            "{:?}",
            index.reads(at(0, "A2"))
        );
        assert_eq!(index.formula_cells().count(), 0);
    }

    #[test]
    fn a_reference_to_a_sheet_that_does_not_exist_indexes_nothing() {
        let d = doc(&[("Sheet1", &[(0, 0, "=[Nope.A1]")])], &[]);
        let index = RefIndex::build(&d);
        assert!(
            index.reads(at(0, "A1")).is_empty(),
            "{:?}",
            index.reads(at(0, "A1"))
        );
    }

    #[test]
    fn a_cell_read_twice_by_one_formula_lists_that_formula_once() {
        let d = doc(
            &[(
                "Sheet1",
                &[(0, 0, "1"), (1, 0, "2"), (2, 0, "=[.A1]+SUM([.A1:.A2])")],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        assert_eq!(index.dependents(at(0, "A1")), [at(0, "A3")]);
    }

    /// A trace's tree as `Sheet!A1` lines, two spaces per level, `!` after an entry closing a
    /// cycle.
    fn tree(entries: &[Entry]) -> Vec<String> {
        fn walk(entries: &[Entry], depth: usize, out: &mut Vec<String>) {
            for entry in entries {
                let start = Pos::new(entry.area.rows.start, entry.area.cols.start);
                let end = Pos::new(entry.area.rows.end - 1, entry.area.cols.end - 1);
                let mut line = format!(
                    "{}{}!{}",
                    "  ".repeat(depth),
                    entry.area.sheet,
                    crate::a1::format(None, start)
                );
                if end != start {
                    line.push(':');
                    line += &crate::a1::format(None, end);
                }
                if entry.closes_cycle {
                    line.push('!');
                }
                out.push(line);
                walk(&entry.next, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(entries, 0, &mut out);
        out
    }

    #[test]
    fn an_input_is_read_by_formulas_and_a_range_opens_to_the_formulas_in_it() {
        let d = doc(
            &[
                (
                    "Sheet1",
                    &[
                        (0, 0, "1"),
                        (1, 0, "=[.A1]*2"),
                        (2, 0, "5"),
                        (3, 0, "=SUM([.A1:.A3])"),
                    ],
                ),
                ("Sheet2", &[(0, 0, "=[Sheet1.A4]")]),
            ],
            &[],
        );
        let index = RefIndex::build(&d);
        let input = index.dependencies(at(0, "A1"), 3);
        assert_eq!(input.reads, []);
        assert_eq!(
            tree(&input.read_by),
            ["0!A2", "  0!A4", "    1!A1", "0!A4", "  1!A1"]
        );
        assert_eq!(input.incomplete, []);

        let total = index.dependencies(at(1, "A1"), 3);
        assert_eq!(tree(&total.reads), ["0!A4", "  0!A1:A3", "    0!A2"]);
        assert_eq!(total.read_by, []);

        let one_level = index.dependencies(at(1, "A1"), 1);
        assert_eq!(tree(&one_level.reads), ["0!A4"]);
    }

    #[test]
    fn a_cycle_is_marked_where_it_closes_and_not_followed() {
        let d = doc(
            &[(
                "Sheet1",
                &[
                    (0, 0, "=[.A1]"),
                    (0, 1, "=[.C1]"),
                    (0, 2, "=SUM([.A1:.B1])"),
                ],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        assert_eq!(tree(&index.dependencies(at(0, "A1"), 5).reads), ["0!A1!"]);
        assert_eq!(
            tree(&index.dependencies(at(0, "B1"), 5).reads),
            ["0!C1", "  0!A1:B1!"]
        );
        assert_eq!(
            tree(&index.dependencies(at(0, "B1"), 5).read_by),
            ["0!C1", "  0!B1!"]
        );
    }

    #[test]
    fn a_formula_building_its_reference_makes_the_answer_incomplete() {
        let d = doc(
            &[(
                "Sheet1",
                &[(0, 0, "1"), (1, 0, "=OFFSET([.A1];1;0)"), (2, 0, "=[.A2]")],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        let trace = index.dependencies(at(0, "A3"), 3);
        assert_eq!(tree(&trace.reads), ["0!A2", "  0!A1"]);
        assert_eq!(
            trace.incomplete,
            [
                Incomplete::Evaluated(at(0, "A2")),
                Incomplete::EvaluatedElsewhere(1)
            ]
        );
    }

    #[test]
    fn what_resolves_to_nothing_is_listed_as_it_is_written() {
        let d = doc(
            &[(
                "Sheet1",
                &[
                    (0, 0, "1"),
                    (1, 0, "=[.A1]+[Nope.A1]+#REF!+nobody"),
                    (2, 0, "=[.A2]"),
                ],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        let direct = index.dependencies(at(0, "A2"), 1);
        assert_eq!(direct.broken, ["Nope.A1", "#REF!", "nobody"]);
        assert_eq!(tree(&direct.reads), ["0!A1"]);
        let deeper = index.dependencies(at(0, "A3"), 2);
        assert_eq!(deeper.broken, Vec::<String>::new());
        assert_eq!(deeper.reads[0].broken, ["Nope.A1", "#REF!", "nobody"]);
        let shallow = index.dependencies(at(0, "A3"), 1);
        assert_eq!(shallow.reads[0].broken, Vec::<String>::new());
    }

    #[test]
    fn a_trace_goes_through_names_and_across_sheets() {
        let d = doc(
            &[
                (
                    "Sheet1",
                    &[
                        (0, 0, "1"),
                        (1, 0, "=rate*2"),
                        (2, 0, "=SUM([.A1:Sheet2.A1])"),
                    ],
                ),
                ("Sheet2", &[(0, 0, "3")]),
            ],
            &[("rate", "[$Sheet1.$A$1]")],
        );
        let index = RefIndex::build(&d);
        assert_eq!(tree(&index.dependencies(at(0, "A2"), 1).reads), ["0!A1"]);
        // A reference spanning two sheets is one area on each.
        assert_eq!(
            tree(&index.dependencies(at(0, "A3"), 1).reads),
            ["0!A1", "1!A1"]
        );
        assert_eq!(tree(&index.dependencies(at(1, "A1"), 1).read_by), ["0!A3"]);
        assert_eq!(
            tree(&index.dependencies(at(0, "A1"), 1).read_by),
            ["0!A2", "0!A3"]
        );
    }

    #[test]
    fn past_the_index_limit_a_trace_says_it_is_incomplete() {
        let d = doc(&[("Sheet1", &[(0, 1, "=SUM([.A1:.A9])")])], &[]);
        assert!(!RefIndex::up_to(&d, 9).truncated());
        let index = RefIndex::up_to(&d, 8);
        assert!(index.truncated());
        let trace = index.dependencies(at(0, "A1"), 1);
        assert_eq!(trace.incomplete, [Incomplete::IndexFull]);
    }

    #[test]
    fn an_area_of_up_to_wide_cells_is_indexed_cell_by_cell() {
        let square = format!("=SUM([.G9:.J{}])", WIDE / 4 + 8);
        let taller = format!("=SUM([.G9:.J{}])", WIDE / 4 + 9);
        let d = doc(
            &[(
                "Sheet1",
                &[(0, 5, square.as_str()), (1, 5, taller.as_str())],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        let wide: Vec<Address> = index.read_by_wide.iter().map(|(_, at)| *at).collect();
        assert_eq!(wide, [at(0, "F2")]);
        assert_eq!(index.read_by.len(), usize::try_from(WIDE).unwrap());
    }

    #[test]
    fn a_wide_area_is_kept_whole_and_still_answers_for_every_cell() {
        let d = doc(
            &[(
                "Sheet1",
                &[(0, 1, "=SUM([.A2:.A22222222])"), (1, 1, "=[.A5]")],
            )],
            &[],
        );
        let index = RefIndex::build(&d);
        assert!(!index.truncated());
        assert_eq!(
            index.read_by_wide.len(),
            1,
            "B2's one cell is indexed as a cell"
        );
        assert_eq!(index.dependents(at(0, "A5")), [at(0, "B1"), at(0, "B2")]);
        assert!(index.is_referenced(at(0, "A22222222")));
        assert!(!index.is_referenced(at(0, "A1")));
        assert!(!index.is_referenced(at(0, "C5")));
    }

    #[test]
    fn a_trace_marks_and_lists_in_one_order_for_every_client() {
        use crate::{App, RecalcMode};
        let app = App::new();
        for (row, col, text) in [
            (0, 0, "1"),
            (1, 0, "=[.A1]"),
            (2, 0, "=[.A2]+[Nope.A1]"),
            (3, 0, "=[.A3]"),
        ] {
            app.enter(0, Pos::new(row, col), text, RecalcMode::Document)
                .unwrap();
        }
        let found = app.dependencies(0, Pos::new(2, 0), 2).unwrap();
        let marks: Vec<(u32, Mark)> = found
            .marks(0)
            .into_iter()
            .map(|(area, mark)| (area.rows.start, mark))
            .collect();
        let mark = |reads, direct| Mark { reads, direct };
        assert_eq!(
            marks,
            [
                (0, mark(true, false)),
                (1, mark(true, true)),
                (3, mark(false, true))
            ]
        );
        assert_eq!(
            Mark::at(&found.marks(0), at(0, "A2")),
            Some(mark(true, true))
        );
        assert_eq!(found.marks(1), []);

        let lines: Vec<(Section, usize, String, Listed)> = found
            .lines(&app)
            .unwrap()
            .into_iter()
            .map(|line| (line.section, line.depth, line.place, line.listed))
            .collect();
        let cell = |shown: &str| Listed::Cell(shown.to_owned());
        assert_eq!(
            lines,
            [
                (Section::Reads, 0, "Sheet1.A2".to_owned(), cell("1")),
                (Section::Reads, 1, "Sheet1.A1".to_owned(), cell("1")),
                (Section::Reads, 0, "Nope.A1".to_owned(), Listed::Broken),
                (Section::ReadBy, 0, "Sheet1.A4".to_owned(), cell("#REF!")),
            ]
        );
    }

    #[test]
    fn indirect_or_offset_anywhere_in_a_formula_makes_it_incomplete() {
        for formula in [
            "=INDIRECT(\"A1\")",
            "=1+OFFSET([.A1];0;0)",
            "=OFFSET([.A1];0;0)+1",
            "=SUM(lately)",
        ] {
            let d = doc(
                &[("Sheet1", &[(0, 0, "1"), (1, 0, formula)])],
                &[("lately", "OFFSET([.$A$1];0;0;1;1)")],
            );
            let trace = RefIndex::build(&d).dependencies(at(0, "A2"), 1);
            assert_eq!(
                trace.incomplete,
                [
                    Incomplete::Evaluated(at(0, "A2")),
                    Incomplete::EvaluatedElsewhere(1)
                ],
                "{formula}"
            );
        }
        let d = doc(&[("Sheet1", &[(0, 0, "1"), (1, 0, "=1+[.A1]")])], &[]);
        let trace = RefIndex::build(&d).dependencies(at(0, "A2"), 1);
        assert_eq!(trace.incomplete, []);
    }

    #[test]
    fn a_long_answer_is_cut_once_where_it_reaches_the_limit() {
        let mut cells = vec![(0, 0, "1"), (0, 1, "=[.A1]"), (1, 1, "=[.A1]")];
        let rows = u32::try_from(MAX_ENTRIES).unwrap();
        cells.extend((0..=rows).map(|row| (row, 2, "=[.B1]")));
        let d = doc(&[("Sheet1", &cells)], &[]);
        let trace = RefIndex::build(&d).dependencies(at(0, "A1"), 2);
        assert_eq!(trace.incomplete, [Incomplete::Cut]);
        assert_eq!(trace.read_by.len(), 1, "B2 is past the limit");
        assert_eq!(trace.read_by[0].next.len(), MAX_ENTRIES - 1);
    }

    #[test]
    fn a_chart_reading_a_cell_twice_is_one_reader_and_each_cell_counts_to_the_limit() {
        use crate::{App, ChartKind, ChartSpec};
        let app = App::new();
        app.set_cell(0, Pos::new(0, 0), 1.0).unwrap();
        let spec = |categories: &str, series: &[&str]| ChartSpec {
            categories: Some(categories.to_owned()),
            series: series.iter().map(|s| ((*s).to_owned(), None)).collect(),
            ..ChartSpec::new(ChartKind::Bar)
        };
        app.add_chart(
            0,
            &spec("Sheet1.A1:Sheet1.A2", &["Sheet1.A1:Sheet1.A2"]),
            "0cm",
            "0cm",
            "8cm",
            "6cm",
        )
        .unwrap();
        let found = app.dependencies(0, Pos::new(0, 0), 1).unwrap();
        assert_eq!(found.charts.len(), 1);

        app.add_chart(
            0,
            &spec("Sheet1.A1:Sheet1.A100", &["Sheet1.B1:Sheet1.B2"]),
            "0cm",
            "0cm",
            "8cm",
            "6cm",
        )
        .unwrap();
        let state = app.state.read().unwrap();
        assert!(RefIndex::up_to(&state.doc, 100).truncated());
    }

    #[test]
    fn every_reason_says_what_it_is_about() {
        use crate::{App, RecalcMode};
        let app = App::new();
        app.enter(0, Pos::new(1, 0), "=INDIRECT(\"A1\")", RecalcMode::Document)
            .unwrap();
        let says = |reason: Incomplete| reason.says(&app).unwrap();
        assert_eq!(
            says(Incomplete::Evaluated(at(0, "A2"))),
            "Sheet1.A2 calls OFFSET or INDIRECT, which read cells only calculating knows"
        );
        assert_eq!(
            says(Incomplete::EvaluatedElsewhere(2)),
            "2 formulas call OFFSET or INDIRECT and may read this cell too"
        );
        assert_eq!(
            says(Incomplete::IndexFull),
            "the document has too many references to list them all"
        );
        assert_eq!(
            says(Incomplete::Cut),
            "the list stops here; ask for fewer levels"
        );
    }

    #[test]
    fn names_are_followed_to_a_fixed_depth() {
        for (last, reads) in [(MAX_NAME_DEPTH - 1, true), (MAX_NAME_DEPTH, false)] {
            let names: Vec<(String, String)> = (0..=last)
                .map(|k| {
                    let body = if k == last {
                        "[.A1]+0".to_owned()
                    } else {
                        format!("n{}+0", k + 1)
                    };
                    (format!("n{k}"), body)
                })
                .collect();
            let names: Vec<(&str, &str)> = names
                .iter()
                .map(|(name, body)| (name.as_str(), body.as_str()))
                .collect();
            let d = doc(&[("Sheet1", &[(0, 0, "1"), (1, 0, "=n0")])], &names);
            let index = RefIndex::build(&d);
            assert_eq!(index.is_referenced(at(0, "A1")), reads, "{last} deep");
        }
    }

    /// B1 is in the rectangle and is neither end of it.
    #[test]
    fn a_range_between_names_reads_what_lies_between() {
        let d = doc(
            &[("Sheet1", &[(4, 0, "=SUM(top:end)")])],
            &[("top", "[.A1]"), ("end", "[.B2]")],
        );
        assert!(RefIndex::build(&d).is_referenced(at(0, "B1")));

        for (last, reads) in [(MAX_NAME_DEPTH - 1, true), (MAX_NAME_DEPTH, false)] {
            let names: Vec<(String, String)> = (0..=last)
                .map(|k| {
                    let next = format!("n{}", k + 1);
                    (
                        format!("n{k}"),
                        if k == last { "[.A1]".into() } else { next },
                    )
                })
                .collect();
            let names: Vec<(&str, &str)> = (names.iter())
                .map(|(name, body)| (name.as_str(), body.as_str()))
                .collect();
            let d = doc(&[("Sheet1", &[(4, 0, "=SUM(n0:[.B2])")])], &names);
            let index = RefIndex::build(&d);
            assert_eq!(index.is_referenced(at(0, "B1")), reads, "{last} deep");
        }
    }

    /// A formula's cells, a wide area, a rule's cells and a chart's each count towards the limit.
    #[test]
    fn whatever_reads_a_cell_counts_to_the_limit() {
        use crate::{Chart, ChartKind, ChartSeries};
        let full_at = |d: &Document| {
            (0..100)
                .find(|limit| !RefIndex::up_to(d, *limit).truncated())
                .unwrap()
        };
        let mut d = doc(
            &[(
                "Sheet1",
                &[
                    (0, 5, "=SUM([.A1:.A3])+[.A2]"),
                    (1, 5, "=SUM([.A1:.A99999])"),
                    (2, 5, "=[.A1]"),
                ],
            )],
            &[],
        );
        assert_eq!(full_at(&d), 5, "three cells, an area and a cell");
        let index = RefIndex::build(&d);
        assert_eq!(
            ["A1", "A2", "A3"].map(|cell| index.singled_out_by(at(0, cell))),
            [1, 1, 0]
        );

        let rule = crate::rule::Rule::over(
            Pos::new(0, 7),
            Pos::new(1, 7),
            "[.A1]>[.B1]",
            crate::style::CellStyle::default(),
        );
        d.sheets[0].set_rules(vec![rule]);
        // A1, B1, A2 and B2, and the two cells covered, the second only looked at when there is
        // room left.
        assert_eq!(full_at(&d), 5 + 4);
        let index = RefIndex::build(&d);
        assert!(index.read_by_a_rule(at(0, "B2")));
        assert!(!index.read_by_a_rule(at(0, "C1")));

        let mut chart = Chart::new(
            ChartKind::Bar,
            "0cm".into(),
            "0cm".into(),
            "8cm".into(),
            "6cm".into(),
        );
        chart.series.push(ChartSeries {
            values: "Sheet1.A1:Sheet1.A4".into(),
            label: None,
            color: None,
            point_colors: Vec::new(),
            name: None,
            kind: None,
        });
        d.sheets[0].insert_chart(0, chart);
        assert_eq!(full_at(&d), 10 + 5);
    }

    /// What an operand of `:` and `!` denotes: through parentheses, names and `~`.
    #[test]
    fn a_reference_operator_looks_through_its_operands() {
        let d = doc(
            &[(
                "Sheet1",
                &[
                    (9, 0, "=SUM(([.A1]):[.B2])"),
                    (9, 1, "=SUM(first:[.B1])"),
                    (9, 2, "=([.A1:.A3]~[.C1:.C3])![.A2:.C2]"),
                    (9, 3, "=same"),
                ],
            )],
            &[("first", "[.$A$1]"), ("same", "same")],
        );
        let index = RefIndex::build(&d);
        assert_eq!(
            reads(&index, at(0, "A10")),
            ["0!A1", "0!A2", "0!B1", "0!B2"]
        );
        assert_eq!(reads(&index, at(0, "B10")), ["0!A1", "0!B1"]);
        assert_eq!(reads(&index, at(0, "C10")), ["0!A2", "0!C2"]);
        assert_eq!(reads(&index, at(0, "D10")), Vec::<String>::new());
    }

    /// Sixty names, each using the next one twice, are sixty names to read and not 2^60.
    #[test]
    fn a_name_used_twice_is_read_once() {
        for operator in ['+', ':', '~', '!'] {
            let names: Vec<(String, String)> = (0..60)
                .map(|k| match k {
                    59 => ("n59".to_owned(), "[.$A$1]".to_owned()),
                    _ => (format!("n{k}"), format!("n{0}{operator}n{0}", k + 1)),
                })
                .collect();
            let names: Vec<(&str, &str)> = names
                .iter()
                .map(|(name, body)| (name.as_str(), body.as_str()))
                .collect();
            let d = doc(&[("Sheet1", &[(0, 0, "1"), (1, 0, "=SUM(n0)")])], &names);
            assert_eq!(
                reads(&RefIndex::build(&d), at(0, "A2")),
                ["0!A1"],
                "{operator}"
            );
        }
    }
}
