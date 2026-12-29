// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Two versions of a spreadsheet made from one, merged cell by cell ([`crate::App::merge_changes`],
//! `doc/merge.md`).
//!
//! `theirs` is changed by [`Action`]s, so it saves like any edit of it. A sheet put in, or rows that
//! moved, leave no address to compare by: then the whole document is one clash. What the model does
//! not read ([`Unread`]) cannot be carried over, so finding `mine` changed some of it is a clash as
//! well.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::odf::conditional::BarSaid;
use grind_core::odf::{Meta, Read, Unread, Vocabulary};
use grind_core::{Clash, Outcome, Side, Taken, choose, merge_meta, tr_later};

use crate::action::Action;
use crate::chart::Chart;
use crate::diff;
use crate::formula::lex::column_name;
use crate::formula::parse::Expr;
use crate::model::{CellValue, Document, NumberKind, Pos, Sheet, Span};
use crate::rule::Rule;
use crate::style::CellStyle;
use crate::validation::Validation;
use crate::{Form, Result, a1};

/// Who settles a clash; `None` leaves it open.
type Settle<'a> = &'a dyn Fn(&Clash) -> Option<Side>;

/// `theirs` with what `mine` changed since `base`, or as it was where a clash is left open.
pub(crate) struct Merged {
    pub outcome: Outcome,
    /// What makes `theirs` the merged document.
    pub action: Option<Action>,
    /// The document `action` is for, where that is not `theirs`.
    pub instead: Option<Document>,
}

pub(crate) fn merge(
    base: &Document,
    mine: &Document,
    theirs: &Document,
    settle: Settle,
) -> Result<Merged> {
    // Read back from what they save, so that all are the documents their files say.
    let (base, _) = saved(base, None)?;
    let form = form_of(&base);
    let (mine, mine_file) = saved(mine, form)?;
    let (as_saved, theirs_file) = saved(theirs, form)?;

    let done = |clashes, instead: Option<Document>| Merged {
        outcome: Outcome {
            settled: true,
            changed: instead.is_some(),
            clashes,
            stale: Vec::new(),
        },
        action: None,
        instead,
    };
    let my_shape = reshaped(&base, &mine);
    let their_shape = reshaped(&base, &as_saved);
    let mine_left = left(&base, &mine, &mine_file, my_shape.is_some())?;
    if my_shape.is_none() && mine_left.is_empty() && same(&base, &mine) {
        return Ok(done(Vec::new(), None));
    }
    let theirs_left = left(&base, &as_saved, &theirs_file, their_shape.is_some())?;
    if their_shape.is_none() && theirs_left.is_empty() && same(&base, &as_saved) {
        // Only mine changed: theirs says what base does, so what cannot be carried over need not be.
        if my_shape.is_some() || !mine_left.is_empty() {
            return Ok(done(Vec::new(), Some(mine)));
        }
    }
    if mine_file == theirs_file
        || (reshaped(&as_saved, &mine).is_none()
            && same(&as_saved, &mine)
            && unread(&mine_file)? == unread(&theirs_file)?)
    {
        return Ok(done(Vec::new(), None));
    }
    if my_shape.is_some() || their_shape.is_some() {
        let clash = Clash {
            at: "document".to_owned(),
            what: tr_later!("structure").to_owned(),
            mine: my_shape.into_iter().collect(),
            theirs: their_shape.into_iter().collect(),
        };
        let side = settle(&clash);
        let mut merged = done(vec![clash], (side == Some(Side::Mine)).then_some(mine));
        merged.outcome.settled = side.is_some();
        return Ok(merged);
    }

    let mut clashes = Vec::new();
    let mut settled = true;
    let mut onto = Side::Theirs;
    if !mine_left.within(&theirs_left) {
        let clash = Clash {
            at: "document".to_owned(),
            what: tr_later!("what a merge cannot carry").to_owned(),
            mine: mine_left.named(),
            theirs: theirs_left.named(),
        };
        match settle(&clash) {
            Some(side) => onto = side,
            None => settled = false,
        }
        clashes.push(clash);
    }
    // What is kept from a side that cannot be carried is kept by building on that side's file.
    let (plan, instead) = match onto {
        Side::Theirs => (plan(&base, &mine, theirs, settle), None),
        Side::Mine => {
            let flipped = |clash: &Clash| settle(&clash.clone().flipped()).map(Side::other);
            let mut plan = plan(&base, &as_saved, &mine, &flipped);
            plan.clashes = plan.clashes.into_iter().map(Clash::flipped).collect();
            (plan, Some(mine))
        }
    };
    settled &= plan.settled;
    clashes.extend(plan.clashes);
    let changes = settled && (instead.is_some() || !plan.actions.is_empty());
    Ok(Merged {
        outcome: Outcome {
            clashes,
            settled,
            changed: changes,
            stale: Vec::new(),
        },
        action: (settled && !plan.actions.is_empty()).then_some(Action::Batch(plan.actions)),
        instead: instead.filter(|_| settled),
    })
}

fn form_of(doc: &Document) -> Option<Form> {
    match &doc.projection_source {
        Some(_) => Some(Form::Projection),
        None => doc.source.as_deref().map(|source| source.form),
    }
}

/// `doc` as its file has it, and that file: in `form` where that is an ODF one and so is `doc`'s.
fn saved(doc: &Document, form: Option<Form>) -> Result<(Document, Vec<u8>)> {
    let own = form_of(doc);
    let form = match (own, form) {
        (Some(Form::Projection), _) | (_, None | Some(Form::Projection)) => own,
        (_, form) => form,
    };
    let bytes = crate::write_bytes(doc, form.unwrap_or(Form::Flat))?;
    Ok((crate::read_bytes("merge", &bytes)?, bytes))
}

/// What is left of `side`'s changes once those the model holds were made to `base` and saved.
struct Left {
    unread: Unread,
    /// Changes the model holds that did not come out as `side` has them.
    modelled: Vec<String>,
}

impl Left {
    fn is_empty(&self) -> bool {
        self.modelled.is_empty() && self.unread == Unread::default()
    }

    fn within(&self, other: &Left) -> bool {
        self.modelled.iter().all(|m| other.modelled.contains(m))
            && self.unread.within(&other.unread)
    }

    fn named(&self) -> Vec<String> {
        let mut named = self.modelled.clone();
        named.extend(self.unread.named());
        named
    }
}

fn left(base: &Document, side: &Document, file: &[u8], reshaped: bool) -> Result<Left> {
    let mut out = Left {
        unread: Unread::default(),
        modelled: Vec::new(),
    };
    if reshaped {
        return Ok(out);
    }
    let mut made = base.clone();
    let actions = plan(base, side, base, &|_| None).actions;
    if made.apply(Action::Batch(actions)).is_none() {
        out.modelled
            .push("an edit that could not be made again".to_owned());
        return Ok(out);
    }
    let form = form_of(side).unwrap_or(Form::Flat);
    let bytes = match crate::write_bytes(&made, form) {
        Ok(bytes) => bytes,
        Err(error) => {
            out.modelled.push(error.to_string());
            return Ok(out);
        }
    };
    if bytes == file {
        return Ok(out);
    }
    let made = crate::read_bytes("merge", &bytes)?;
    out.modelled = plan(&made, side, &made, &|_| None).named;
    if (made.null_date, made.null_year) != (side.null_date, side.null_year) {
        out.modelled.push("the date system".to_owned());
    }
    out.unread = unread(file)?.beyond(&unread(&bytes)?);
    Ok(out)
}

fn unread(file: &[u8]) -> Result<Unread> {
    Ok(Unread::of(file, Cells::default())?)
}

fn same(one: &Document, other: &Document) -> bool {
    plan(one, other, one, &|_| None).actions.is_empty()
}

/// What `side` did to `base` that leaves no address to compare the two by, in words.
fn reshaped(base: &Document, side: &Document) -> Option<String> {
    let names = |doc: &Document| -> Vec<String> {
        doc.sheets.iter().map(|sheet| sheet.name.clone()).collect()
    };
    if names(base) != names(side) {
        return Some("sheets were added, removed, renamed or moved".to_owned());
    }
    (base.sheets.iter().zip(&side.sheets)).find_map(|(was, now)| {
        let (was_cells, now_cells) = (typed(was), typed(now));
        if was_cells == now_cells {
            return None;
        }
        [("rows", false), ("columns", true)]
            .into_iter()
            .find(|(_, across)| {
                displaced(&was_cells, &now_cells, *across) || slid(was, now, *across)
            })
            .map(|(lines, _)| format!("{lines} were inserted, removed or moved on {}", now.name))
    })
}

fn line(pos: Pos, across: bool) -> u32 {
    if across { pos.col } else { pos.row }
}

/// Every cell that holds what somebody typed, no formula, as text.
fn typed(sheet: &Sheet) -> BTreeMap<Pos, String> {
    sheet
        .holding()
        .into_iter()
        .filter(|&pos| sheet.formula(pos).is_none() && sheet.matrix_at(pos).is_none())
        .map(|pos| (pos, diff::shown(&sheet.get(pos))))
        .collect()
}

/// Whether rows (or, `across`, columns) are now somewhere else: of what stands once in each
/// version, most of a line's went to another one. A single value found elsewhere is an edit.
fn displaced(was: &BTreeMap<Pos, String>, now: &BTreeMap<Pos, String>, across: bool) -> bool {
    let once = |cells: &BTreeMap<Pos, String>| -> HashMap<String, Option<Pos>> {
        let mut out: HashMap<String, Option<Pos>> = HashMap::new();
        for (pos, text) in cells {
            out.entry(text.clone())
                .and_modify(|at| *at = None)
                .or_insert(Some(*pos));
        }
        out
    };
    let after = once(now);
    let mut lines: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
    for (text, at) in once(was) {
        if let (Some(from), Some(Some(to))) = (at, after.get(&text)) {
            let count = lines.entry(line(from, across)).or_default();
            count.0 += 1;
            count.1 += usize::from(line(from, across) != line(*to, across));
        }
    }
    let moved: Vec<usize> = lines
        .into_values()
        .filter(|(found, moved)| moved * 2 > *found)
        .map(|(_, moved)| moved)
        .collect();
    moved.iter().sum::<usize>() > 1
}

/// Whether the last lines are the same ones further along: a line put in or taken out above
/// them, told without anything standing only once.
fn slid(was: &Sheet, now: &Sheet, across: bool) -> bool {
    let lines = |sheet: &Sheet| -> Vec<String> {
        let mut out: Vec<(String, String)> = Vec::new();
        for pos in sheet.holding() {
            let at = line(pos, across) as usize;
            if out.len() <= at {
                out.resize_with(at + 1, Default::default);
            }
            let said = format!("{}:{};", line(pos, !across), diff::shown(&sheet.get(pos)));
            if sheet.formula(pos).is_some() {
                out[at].1.push_str(&said);
            } else {
                out[at].0.push_str(&said);
            }
        }
        // A total is told by what it shows only in a line of nothing but formulas.
        let told = |(typed, computed): (String, String)| {
            if typed.is_empty() { computed } else { typed }
        };
        out.into_iter().map(told).collect()
    };
    let (was, now) = (lines(was), lines(now));
    if was.len() == now.len() {
        return false;
    }
    let tail = (was.iter().rev().zip(now.iter().rev()))
        .take_while(|(a, b)| a == b)
        .count();
    (was.len() - tail..was.len()).any(|at| {
        let (here, there) = (&was[at], now.get(at));
        !here.is_empty() && there != Some(here)
    })
}

/// What a cell holds, its cached value left out where that is computed.
#[derive(Clone, Debug)]
struct Held {
    formula: Option<String>,
    value: CellValue,
    kind: Option<NumberKind>,
}

impl PartialEq for Held {
    fn eq(&self, other: &Self) -> bool {
        let formulas = match (&self.formula, &other.formula) {
            (Some(a), Some(b)) => diff::same(a, b),
            (None, None) => match (&self.value, &other.value) {
                (CellValue::Number(a), CellValue::Number(b)) => a.to_bits() == b.to_bits(),
                (a, b) => a == b,
            },
            _ => false,
        };
        formulas && self.kind == other.kind
    }
}

fn held(sheet: &Sheet, pos: Pos) -> Held {
    let formula = sheet.formula(pos).map(str::to_owned);
    let computed = formula.is_some() || sheet.matrix_at(pos).is_some();
    Held {
        value: if computed {
            CellValue::Empty
        } else {
            sheet.get(pos)
        },
        formula,
        kind: sheet.kind(pos),
    }
}

/// A sheet's rules, equal when every cell gets the same from both: a file has a rule on its cells,
/// so one range comes back as several where the cells differ otherwise.
struct Rules(Vec<Rule>);

impl Rules {
    /// Where one of the rules starts or stops, by row and by column.
    fn edges(&self) -> [BTreeSet<u32>; 2] {
        let mut out = [BTreeSet::new(), BTreeSet::new()];
        for (start, end) in self.0.iter().flat_map(|rule| &rule.ranges) {
            out[0].extend([start.row, end.row.saturating_add(1)]);
            out[1].extend([start.col, end.col.saturating_add(1)]);
        }
        out
    }

    /// What `pos` gets, first to last. The same rule again never draws.
    fn at(&self, pos: Pos) -> Vec<(Option<Expr>, &str, &CellStyle)> {
        let mut out = Vec::new();
        for rule in self.0.iter().filter(|rule| rule.covers(pos)) {
            let condition = rule.condition_at(pos);
            let unread = match condition {
                Some(_) => "",
                None => rule.condition.as_str(),
            };
            let gets = (condition, unread, &rule.style);
            if !out.contains(&gets) {
                out.push(gets);
            }
        }
        out
    }
}

impl PartialEq for Rules {
    fn eq(&self, other: &Self) -> bool {
        if self.0 == other.0 {
            return true;
        }
        // Between two edges every cell gets what the first one does.
        let ([mut rows, mut cols], [more_rows, more_cols]) = (self.edges(), other.edges());
        rows.extend(more_rows);
        cols.extend(more_cols);
        rows.iter().all(|&row| {
            cols.iter().all(|&col| {
                let pos = Pos::new(row, col);
                self.at(pos) == other.at(pos)
            })
        })
    }
}

/// What a sheet's cells accept, equal when every one accepts the same.
struct Accepted(Vec<Validation>);

impl PartialEq for Accepted {
    fn eq(&self, other: &Self) -> bool {
        crate::validation::same(&self.0, &other.0)
    }
}

type Area = (Pos, Pos);

/// What a merge has to do to `theirs`.
#[derive(Default)]
struct Plan {
    actions: Vec<Action>,
    clashes: Vec<Clash>,
    settled: bool,
    /// What the actions are about, for a person.
    named: Vec<String>,
}

struct Planner<'a> {
    settle: Settle<'a>,
    /// The merged document's, to name a date in a clash.
    null_date: i64,
    out: Plan,
}

impl Planner<'_> {
    fn clash(&mut self, clash: Clash) -> Option<Side> {
        let side = (self.settle)(&clash);
        self.out.settled &= side.is_some();
        self.out.clashes.push(clash);
        side
    }

    /// The three-way rule over `[base, mine, theirs]`: mine, where it is what the merged document
    /// has and theirs does not.
    fn take<T: PartialEq>(
        &mut self,
        at: &str,
        what: &str,
        [base, mine, theirs]: [T; 3],
        shown: impl Fn(&T) -> Vec<String>,
    ) -> Option<T> {
        let side = match choose(&base, &mine, &theirs) {
            Taken::From(side) => side,
            Taken::Clash => self.clash(Clash {
                at: at.to_owned(),
                what: what.to_owned(),
                mine: shown(&mine),
                theirs: shown(&theirs),
            })?,
        };
        (side == Side::Mine).then(|| {
            self.out.named.push(format!("{at}: {what}"));
            mine
        })
    }

    fn act(&mut self, action: Action) {
        self.out.actions.push(action);
    }
}

fn plan(base: &Document, mine: &Document, theirs: &Document, settle: Settle) -> Plan {
    let mut p = Planner {
        settle,
        null_date: theirs.null_date,
        out: Plan {
            settled: true,
            ..Plan::default()
        },
    };
    let docs = [base, mine, theirs];
    for index in 0..theirs.sheets.len() {
        if let [Some(b), Some(m), Some(t)] = docs.map(|doc| doc.sheet(index)) {
            sheet(&mut p, index, [b, m, t]);
        }
    }
    let names: BTreeSet<&String> = docs.iter().flat_map(|doc| doc.names.keys()).collect();
    for name in names {
        // Compared as formulas are, spelled however each writer spells one.
        let of = docs.map(|doc| {
            doc.names.get(name).map(|to| Held {
                formula: Some(to.clone()),
                value: CellValue::Empty,
                kind: None,
            })
        });
        let spelled = docs.map(|doc| doc.name_spelling(name).to_owned());
        let shown = |held: &Option<Held>| {
            let formula = held.as_ref().and_then(|held| held.formula.clone());
            formula.into_iter().collect()
        };
        if let Some(taken) = p.take(
            &format!("name {}", spelled[1]),
            tr_later!("name"),
            of,
            shown,
        ) {
            p.act(Action::SetName {
                name: spelled[1].clone(),
                expression: taken.and_then(|held| held.formula),
            });
        }
    }
    let locale = p.take(
        "document",
        tr_later!("locale"),
        docs.map(|doc| doc.locale.clone()),
        |locale| locale.iter().map(crate::locale::Locale::tag).collect(),
    );
    if let Some(locale) = locale {
        p.act(Action::SetLocale { locale });
    }
    let [b, m, t]: [Meta; 3] = docs.map(crate::meta_of);
    let changes = merge_meta(&b, &m, &t, &mut |clash| p.clash(clash));
    if !changes.is_empty() {
        p.out.named.push("the document's properties".to_owned());
        p.act(Action::SetMeta {
            meta: theirs.meta.then(&changes),
        });
    }
    p.out
}

fn on_off(on: bool) -> Vec<String> {
    vec![if on { "hidden" } else { "shown" }.to_owned()]
}

/// The links in cells' text: with the text where that was taken over, and on their own where both
/// sides have the same.
fn links(p: &mut Planner, index: usize, sheets: [&Sheet; 3], address: &impl Fn(Pos) -> String) {
    let [_, mine, theirs] = sheets;
    let typed: BTreeSet<Pos> = (p.out.actions.iter())
        .filter_map(|action| match action {
            Action::SetCell { sheet, pos, .. } if *sheet == index => Some(*pos),
            _ => None,
        })
        .collect();
    let linked: BTreeSet<Pos> = sheets
        .iter()
        .flat_map(|s| s.links().map(|(pos, _)| pos))
        .collect();
    for pos in linked {
        let links = if typed.contains(&pos) {
            Some(mine.links_at(pos).to_vec()).filter(|links| !links.is_empty())
        } else if mine.get(pos) == theirs.get(pos) {
            let of = sheets.map(|s| s.links_at(pos).to_vec());
            let shown = |links: &Vec<crate::Hyperlink>| {
                links.iter().map(|link| link.href.clone()).collect()
            };
            p.take(&address(pos), tr_later!("link"), of, shown)
        } else {
            None
        };
        if let Some(links) = links {
            p.act(Action::SetLinks {
                sheet: index,
                pos,
                links,
            });
        }
    }
}

fn sheet(p: &mut Planner, index: usize, sheets: [&Sheet; 3]) {
    let [_, mine, theirs] = sheets;
    let name = theirs.name.clone();
    let address = |pos: Pos| a1::format(Some(&name), pos);

    let areas = areas(sheets);
    for &(start, end) in &areas {
        area(p, index, sheets, (start, end), &address(start));
    }
    let inside = |pos: Pos| {
        areas.iter().any(|(start, end)| {
            (start.row..=end.row).contains(&pos.row) && (start.col..=end.col).contains(&pos.col)
        })
    };

    let cells: BTreeSet<Pos> = sheets
        .iter()
        .flat_map(|s| s.holding().into_iter().chain(s.kinds().map(|(pos, _)| pos)))
        .collect();
    for pos in cells {
        if inside(pos) {
            continue;
        }
        let of = sheets.map(|s| held(s, pos));
        if of[1] == of[2] {
            continue;
        }
        let shown = |held: &Held| shown_cell(held);
        if let Some(taken) = p.take(&address(pos), tr_later!("value"), of, shown) {
            hold(p, index, theirs, mine, pos, taken);
        }
    }

    let looks: BTreeSet<Pos> = sheets
        .iter()
        .flat_map(|s| {
            let formats = s.formats().map(|(pos, _)| pos);
            formats.chain(s.styles().map(|(pos, _)| pos))
        })
        .collect();
    for pos in looks {
        let formats = sheets.map(|s| s.format(pos).cloned());
        let shown = |format: &Option<crate::numfmt::Format>| {
            let sample = CellValue::Number(1234.5);
            format.iter().map(|f| f.render(&sample, 0)).collect()
        };
        if let Some(format) = p.take(&address(pos), tr_later!("number format"), formats, shown) {
            p.act(Action::SetFormat {
                sheet: index,
                pos,
                format: format.map(Arc::new),
            });
        }
        let styles = sheets.map(|s| s.style(pos).cloned());
        let shown = |style: &Option<CellStyle>| style.iter().map(look).collect();
        if let Some(style) = p.take(&address(pos), tr_later!("look"), styles, shown) {
            p.act(Action::SetStyle {
                sheet: index,
                pos,
                style: style.map(Arc::new),
            });
        }
    }

    let boxes: BTreeSet<Pos> = sheets
        .iter()
        .flat_map(|s| s.checkboxes().map(|(pos, _)| pos))
        .collect();
    for pos in boxes {
        let of = sheets.map(|s| s.checkbox(pos).cloned());
        let shown = |checkbox: &Option<crate::Checkbox>| {
            let one = |checkbox: &crate::Checkbox| format!("{checkbox:?}");
            checkbox.iter().map(one).collect()
        };
        if let Some(checkbox) = p.take(&address(pos), tr_later!("checkbox"), of, shown) {
            p.act(Action::SetCheckbox {
                sheet: index,
                pos,
                checkbox: checkbox.map(Box::new),
            });
        }
    }

    let commented: BTreeSet<Pos> = sheets
        .iter()
        .flat_map(|s| s.comments().map(|(pos, _)| pos))
        .collect();
    for pos in commented {
        let of = sheets.map(|s| s.comment(pos).cloned());
        let shown = |comment: &Option<crate::Comment>| {
            comment.iter().map(|comment| comment.text.clone()).collect()
        };
        if let Some(comment) = p.take(&address(pos), tr_later!("comment"), of, shown) {
            p.act(Action::SetComment {
                sheet: index,
                pos,
                comment: comment.map(Arc::new),
            });
        }
    }

    links(p, index, sheets, &address);
    tracks(p, index, sheets, &name);
    charts(p, index, sheets, &name);

    let rules = sheets.map(|s| Rules(s.rules().to_vec()));
    let shown = |rules: &Rules| {
        let conditions = rules.0.iter().map(|rule| rule.condition.clone());
        conditions.collect()
    };
    if let Some(Rules(rules)) = p.take(&name, tr_later!("conditional formats"), rules, shown) {
        p.act(Action::SetRules {
            sheet: index,
            rules,
        });
    }
    let bars = sheets.map(|s| s.bars().to_vec());
    let shown = |bars: &Vec<crate::DataBar>| bars.iter().map(crate::DataBar::words).collect();
    if let Some(bars) = p.take(&name, tr_later!("data bars"), bars, shown) {
        p.act(Action::SetBars { sheet: index, bars });
    }
    let accepted = sheets.map(|s| Accepted(s.validations().to_vec()));
    let null_date = p.null_date;
    let shown = |accepted: &Accepted| {
        let words = accepted.0.iter().map(|v| v.accepts.words(null_date));
        words.collect()
    };
    if let Some(Accepted(validations)) = p.take(&name, tr_later!("validation"), accepted, shown) {
        p.act(Action::SetValidations {
            sheet: index,
            validations,
        });
    }
    let filters = sheets.map(|s| s.filter().cloned());
    let shown = |filter: &Option<crate::Filter>| {
        let range = |f: &crate::Filter| {
            format!("{}:{}", a1::format(None, f.start), a1::format(None, f.end))
        };
        filter.iter().map(range).collect()
    };
    if let Some(filter) = p.take(&name, tr_later!("filter"), filters, shown) {
        p.act(Action::SetFilter {
            sheet: index,
            filter: filter.map(Box::new),
        });
    }
    let frozen = sheets.map(Sheet::frozen);
    let shown = |(rows, cols): &(u32, u32)| vec![format!("{rows} rows, {cols} columns")];
    if let Some((rows, cols)) = p.take(&name, tr_later!("frozen rows and columns"), frozen, shown) {
        p.act(Action::SetFrozen {
            sheet: index,
            rows,
            cols,
        });
    }
    print(p, index, sheets, &name);
    let hidden = sheets.map(Sheet::hidden);
    if let Some(hidden) = p.take(&name, tr_later!("sheet"), hidden, |on| on_off(*on)) {
        p.act(Action::SetSheetHidden { index, hidden });
    }
}

/// What a sheet prints. Its page style is a name for something in the file, which stays there.
fn print(p: &mut Planner, index: usize, sheets: [&Sheet; 3], name: &str) {
    let prints = sheets.map(Sheet::print);
    let mut print = prints[2].clone();
    let ranges = prints.map(|p| (p.ranges.clone(), p.withheld));
    let shown = |(ranges, withheld): &(Vec<Area>, bool)| {
        let range = |(start, end): &Area| {
            format!("{}:{}", a1::format(None, *start), a1::format(None, *end))
        };
        let whole = if *withheld {
            "nothing"
        } else {
            "the whole sheet"
        };
        match ranges.as_slice() {
            [] => vec![whole.to_owned()],
            ranges => ranges.iter().map(range).collect(),
        }
    };
    if let Some(ranges) = p.take(name, tr_later!("print range"), ranges, shown) {
        (print.ranges, print.withheld) = ranges;
    }
    let lines = |lines: &Option<(u32, u32)>, say: fn(u32) -> String| {
        let run = lines.map(|(first, last)| format!("{}:{}", say(first), say(last)));
        run.into_iter().collect()
    };
    let rows = prints.map(|p| p.repeat_rows);
    let shown = |rows: &_| lines(rows, |row| (row + 1).to_string());
    if let Some(rows) = p.take(name, tr_later!("repeated rows"), rows, shown) {
        print.repeat_rows = rows;
    }
    let cols = prints.map(|p| p.repeat_cols);
    let shown = |cols: &_| lines(cols, column_name);
    if let Some(cols) = p.take(name, tr_later!("repeated columns"), cols, shown) {
        print.repeat_cols = cols;
    }
    // A break is there or it is not, so what both sides changed they agree on.
    let breaks = |[base, mine, theirs]: [&BTreeSet<u32>; 3]| -> BTreeSet<u32> {
        let changed: BTreeSet<u32> = base ^ mine;
        (theirs - &changed)
            .into_iter()
            .chain(&changed & mine)
            .collect()
    };
    let rows = breaks(prints.map(|p| &p.row_breaks));
    let cols = breaks(prints.map(|p| &p.col_breaks));
    if (&rows, &cols) != (&print.row_breaks, &print.col_breaks) {
        p.out.named.push(format!("{name}: page breaks"));
        (print.row_breaks, print.col_breaks) = (rows, cols);
    }
    if print != *prints[2] {
        p.act(Action::SetPrint {
            sheet: index,
            print: Box::new(print),
        });
    }
}

/// What a style sets, as ODF names it.
fn look(style: &CellStyle) -> String {
    let [left, right, top, bottom] = &style.borders;
    let said: Vec<String> = [
        ("font-weight", &style.font_weight),
        ("font-style", &style.font_style),
        ("font-size", &style.font_size),
        ("color", &style.color),
        ("background-color", &style.background),
        ("text-align", &style.align),
        ("vertical-align", &style.vertical_align),
        ("wrap-option", &style.wrap),
        ("text-underline-style", &style.underline),
        ("text-line-through-style", &style.line_through),
        ("margin-left", &style.indent),
        ("rotation-angle", &style.rotation),
        ("border-left", left),
        ("border-right", right),
        ("border-top", top),
        ("border-bottom", bottom),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some(format!("{name}: {}", value.as_ref()?)))
    .collect();
    said.join("; ")
}

fn shown_cell(held: &Held) -> Vec<String> {
    let said = match &held.formula {
        Some(formula) => match crate::formula::parse::parse(formula) {
            Ok(expr) => format!("={expr}"),
            Err(_) => formula.clone(),
        },
        None => diff::shown(&held.value),
    };
    (!said.is_empty()).then_some(said).into_iter().collect()
}

/// `held` put into `theirs`, with the value `mine` shows for a formula.
fn hold(p: &mut Planner, sheet: usize, theirs: &Sheet, mine: &Sheet, pos: Pos, held: Held) {
    let value = mine.get(pos);
    if held.formula.is_some() || theirs.formula(pos).is_some() {
        p.act(Action::SetFormula {
            sheet,
            pos,
            formula: held.formula,
            value,
        });
    } else {
        p.act(Action::SetCell { sheet, pos, value });
    }
    if theirs.kind(pos) != held.kind {
        p.act(Action::SetKind {
            sheet,
            pos,
            kind: held.kind,
        });
    }
}

/// The rectangles merged as one: every array formula, and every merged range that is not in all
/// three, those that overlap put together.
fn areas(sheets: [&Sheet; 3]) -> Vec<Area> {
    let mut merges: BTreeMap<(Pos, Pos), usize> = BTreeMap::new();
    for sheet in sheets {
        for (anchor, span) in sheet.merges() {
            *merges.entry((anchor, span.end(anchor))).or_default() += 1;
        }
    }
    let mut found: BTreeSet<Area> = merges
        .into_iter()
        .filter(|(_, count)| *count < sheets.len())
        .map(|(area, _)| area)
        .collect();
    for sheet in sheets {
        found.extend(
            sheet
                .matrices()
                .map(|(anchor, span)| (anchor, span.end(anchor))),
        );
    }
    let mut out: Vec<Area> = Vec::new();
    for area in found {
        let mut area = area;
        while let Some(at) = out.iter().position(|(start, end)| {
            start.row <= area.1.row
                && area.0.row <= end.row
                && start.col <= area.1.col
                && area.0.col <= end.col
        }) {
            let (start, end) = out.swap_remove(at);
            area = (
                Pos::new(start.row.min(area.0.row), start.col.min(area.0.col)),
                Pos::new(end.row.max(area.1.row), end.col.max(area.1.col)),
            );
        }
        out.push(area);
    }
    out.sort();
    out
}

/// All a rectangle holds.
#[derive(PartialEq)]
struct Content {
    cells: Vec<(Pos, Held)>,
    merges: Vec<(Pos, Span)>,
    matrices: Vec<(Pos, Span)>,
}

fn content(sheet: &Sheet, (start, end): Area) -> Content {
    let mut at: BTreeSet<Pos> = sheet.holding();
    at.extend(sheet.kinds().map(|(pos, _)| pos));
    Content {
        cells: at
            .range(start..=end)
            .filter(|pos| (start.col..=end.col).contains(&pos.col))
            .map(|&pos| (pos, held(sheet, pos)))
            .filter(|(_, held)| held.formula.is_some() || !held.value.is_empty())
            .collect(),
        merges: sheet.merges_within(start, end),
        matrices: sheet.matrices_within(start, end),
    }
}

fn area(p: &mut Planner, index: usize, sheets: [&Sheet; 3], area: Area, at: &str) {
    let [_, mine, theirs] = sheets;
    let (start, end) = area;
    let spans = |said: &str, spans: &[(Pos, Span)]| -> Vec<String> {
        let one = |(anchor, span): &(Pos, Span)| {
            let end = a1::format(None, span.end(*anchor));
            format!("{said} {}:{end}", a1::format(None, *anchor))
        };
        spans.iter().map(one).collect()
    };
    let shown = |content: &Content| {
        let mut out = spans("merged", &content.merges);
        out.extend(spans("array formula", &content.matrices));
        for (pos, held) in &content.cells {
            for said in shown_cell(held) {
                out.push(format!("{}: {said}", a1::format(None, *pos)));
            }
        }
        out
    };
    let at = format!("{at}:{}", a1::format(None, end));
    let of = sheets.map(|sheet| content(sheet, area));
    let Some(taken) = p.take(&at, tr_later!("cells"), of, shown) else {
        return;
    };
    for (anchor, _) in theirs.merges_within(start, end) {
        p.act(Action::SetMerge {
            sheet: index,
            anchor,
            span: None,
        });
    }
    for (anchor, _) in theirs.matrices_within(start, end) {
        p.act(Action::SetMatrix {
            sheet: index,
            anchor,
            span: None,
        });
    }
    let mut cells = theirs.holding();
    cells.extend(mine.holding());
    for &pos in cells.range(start..=end) {
        if (start.col..=end.col).contains(&pos.col) {
            let mut now = held(mine, pos);
            now.kind = mine.kind(pos);
            hold(p, index, theirs, mine, pos, now);
        }
    }
    for (anchor, span) in taken.merges {
        p.act(Action::SetMerge {
            sheet: index,
            anchor,
            span: Some(span),
        });
    }
    for (anchor, span) in taken.matrices {
        p.act(Action::SetMatrix {
            sheet: index,
            anchor,
            span: Some(span),
        });
    }
}

/// Column widths, row heights and what is hidden by hand.
fn tracks(p: &mut Planner, index: usize, sheets: [&Sheet; 3], name: &str) {
    let every = |of: &dyn Fn(&Sheet) -> Vec<u32>| -> BTreeSet<u32> {
        sheets.iter().flat_map(|s| of(s)).collect()
    };
    let column = |col: u32| format!("column {} on {name}", column_name(col));
    let row = |row: u32| format!("row {} on {name}", row + 1);
    let size = |size: &Option<String>| size.iter().cloned().collect::<Vec<_>>();

    for col in every(&|s| s.col_widths().map(|(col, _)| col).collect()) {
        let of = sheets.map(|s| s.col_width(col).map(str::to_owned));
        if let Some(width) = p.take(&column(col), tr_later!("width"), of, size) {
            p.act(Action::SetColWidth {
                sheet: index,
                col,
                width,
            });
        }
    }
    for at in every(&|s| s.row_heights().map(|(row, _)| row).collect()) {
        let of = sheets.map(|s| {
            s.row_height(at)
                .map(|height| (height.to_owned(), s.row_measured(at)))
        });
        // A height that measures the row's content is nobody's choice: one set by hand goes before
        // it, and of two the higher holds both.
        let choice = |size: &Option<(String, bool)>| size.as_ref().is_some_and(|(_, m)| !m);
        let mm = |size: &Option<(String, bool)>| {
            let height = size.as_ref().and_then(|(h, _)| crate::style::length_mm(h));
            height.unwrap_or(0.0)
        };
        let clash = choose(&of[0], &of[1], &of[2]) == Taken::Clash;
        let height = if clash && !(choice(&of[1]) && choice(&of[2])) {
            let mine = match (choice(&of[1]), choice(&of[2])) {
                (true, _) => true,
                (_, true) => false,
                _ => mm(&of[1]) > mm(&of[2]),
            };
            mine.then(|| of[1].clone())
        } else {
            let shown =
                |s: &Option<(String, bool)>| s.iter().map(|(h, _)| h.clone()).collect::<Vec<_>>();
            p.take(&row(at), tr_later!("height"), of, shown)
        };
        if let Some(height) = height {
            let (height, measured) = height.map_or((None, false), |(h, m)| (Some(h), m));
            p.act(Action::SetRowHeight {
                sheet: index,
                row: at,
                height,
                measured,
            });
        }
    }
    for col in every(&|s| s.hidden_cols().collect()) {
        let of = sheets.map(|s| s.col_hidden(col));
        if let Some(hidden) = p.take(&column(col), tr_later!("hidden"), of, |on| on_off(*on)) {
            p.act(Action::SetColHidden {
                sheet: index,
                col,
                hidden,
            });
        }
    }
    for at in every(&|s| s.manually_hidden_rows().collect()) {
        let of = sheets.map(|s| s.row_manually_hidden(at));
        if let Some(hidden) = p.take(&row(at), tr_later!("hidden"), of, |on| on_off(*on)) {
            p.act(Action::SetRowHidden {
                sheet: index,
                row: at,
                hidden,
            });
        }
    }
}

type Alike<'a> = &'a dyn Fn(&Chart, &Chart) -> bool;

/// Which chart of `side` each of `base` is: itself where it is unchanged, else one left over in the
/// same place or of the same cells, or the one in its turn where as many are left over; and
/// the new ones.
fn paired(base: &[Chart], side: &[Chart]) -> (Vec<Option<usize>>, Vec<usize>) {
    let mut left: Vec<usize> = (0..side.len()).collect();
    let mut at: Vec<Option<usize>> = vec![None; base.len()];
    let place = |chart: &Chart| (chart.x.clone(), chart.y.clone());
    let cells = |chart: &Chart| -> Vec<String> {
        (chart.series.iter().map(|series| series.values.clone())).collect()
    };
    let alike: [Alike; 3] = [&|a, b| a == b, &|a, b| cells(a) == cells(b), &|a, b| {
        place(a) == place(b)
    }];
    for alike in alike {
        for (i, chart) in base.iter().enumerate() {
            if at[i].is_none()
                && let Some(found) = left.iter().position(|&j| alike(chart, &side[j]))
            {
                at[i] = Some(left.remove(found));
            }
        }
    }
    let missing: Vec<usize> = (0..base.len()).filter(|&i| at[i].is_none()).collect();
    if missing.len() == left.len() {
        for (i, j) in missing.into_iter().zip(std::mem::take(&mut left)) {
            at[i] = Some(j);
        }
    }
    (at, left)
}

fn charts(p: &mut Planner, index: usize, sheets: [&Sheet; 3], name: &str) {
    let [base, mine, theirs] = sheets.map(Sheet::charts);
    if mine == theirs {
        return;
    }
    let (my_charts, my_new) = paired(base, mine);
    let (their_charts, their_new) = paired(base, theirs);
    let shown = |chart: &Option<Chart>| {
        let one = |chart: &Chart| {
            let of: Vec<&str> = (chart.series.iter()).map(|s| s.values.as_str()).collect();
            let title = chart.title.clone().unwrap_or_default();
            format!(
                "{:?} {title} {} at {}, {}",
                chart.kind,
                of.join(" "),
                chart.x,
                chart.y
            )
        };
        chart.iter().map(one).collect()
    };
    let mut gone = BTreeSet::new();
    let mut back = Vec::new();
    for (i, chart) in base.iter().enumerate() {
        let of = [
            Some(chart.clone()),
            my_charts[i].map(|j| mine[j].clone()),
            their_charts[i].map(|j| theirs[j].clone()),
        ];
        let at = format!("chart {} on {name}", i + 1);
        match (p.take(&at, tr_later!("chart"), of, shown), their_charts[i]) {
            (Some(Some(chart)), Some(at)) => p.act(Action::ReplaceChart {
                sheet: index,
                index: at,
                chart: Box::new(chart),
            }),
            (Some(Some(chart)), None) => back.push(chart),
            (Some(None), Some(at)) => {
                gone.insert(at);
            }
            _ => {}
        }
    }
    for &at in gone.iter().rev() {
        p.act(Action::RemoveChart {
            sheet: index,
            index: at,
        });
    }
    // New ones of both are kept, in an order that is the same whichever side is asked.
    let mut order: Vec<String> = (0..theirs.len())
        .filter(|at| !gone.contains(at))
        .map(|at| {
            let new = their_new.contains(&at).then(|| format!("{:?}", theirs[at]));
            new.unwrap_or_default()
        })
        .collect();
    let new = my_new.into_iter().map(|j| mine[j].clone());
    for chart in back.into_iter().chain(new) {
        let key = format!("{chart:?}");
        if order.contains(&key) {
            continue;
        }
        let at = order.iter().filter(|other| **other < key).count();
        order.insert(at, key);
        p.out.named.push(format!("a chart on {name}"));
        p.act(Action::InsertChart {
            sheet: index,
            index: at,
            chart: Box::new(chart),
        });
    }
}

/// What the model reads of a spreadsheet's body (`crate::odf::read`).
#[derive(Default)]
struct Cells {
    sheet: String,
    row: u32,
    rows: u32,
    col: u32,
    cols: u32,
    count: i64,
    in_cell: bool,
    in_row: bool,
    /// What the `calcext:conditional-format` open now is about.
    range: String,
    bar: BarSaid,
}

impl Vocabulary for Cells {
    fn open(&mut self, element: &str, attribute: &dyn Fn(&str) -> Option<String>) -> Read {
        self.count = 1;
        let repeated = |name: &str| -> u32 {
            let count = attribute(name).and_then(|n| n.trim().parse().ok());
            count.unwrap_or(1).clamp(1, crate::MAX_ROWS)
        };
        match element {
            "office:spreadsheet"
            | "table:database-ranges"
            | "table:shapes"
            | "calcext:conditional-formats"
            | "table:table-columns"
            | "table:table-rows"
            | "table:table-header-columns"
            | "table:table-header-rows" => Read::Itself,
            "table:named-expressions" => Read::Whole,
            "table:table" => {
                *self = Cells {
                    sheet: attribute("table:name").unwrap_or_default(),
                    count: 1,
                    ..Cells::default()
                };
                Read::Itself
            }
            "table:table-column-group" | "table:table-row-group" => Read::Inside,
            "table:table-column" => {
                self.count = i64::from(repeated("table:number-columns-repeated"));
                Read::Itself
            }
            "table:table-row" => {
                self.rows = repeated("table:number-rows-repeated");
                (self.col, self.in_row) = (0, true);
                self.count = i64::from(self.rows);
                Read::Itself
            }
            "table:table-cell" | "table:covered-table-cell" => {
                self.cols = repeated("table:number-columns-repeated");
                self.in_cell = true;
                self.count = i64::from(self.rows) * i64::from(self.cols);
                Read::Itself
            }
            "calcext:conditional-format" => {
                self.range = attribute("calcext:target-range-address").unwrap_or_default();
                Read::Itself
            }
            "calcext:condition" => {
                let said = |name| attribute(name).unwrap_or_default();
                let (value, base) = (said("calcext:value"), said("calcext:base-cell-address"));
                match crate::odf::conditional::condition(&value, &base, &self.sheet) {
                    Some(_) => Read::Whole,
                    None => Read::None,
                }
            }
            "calcext:data-bar" => {
                let said = |name: &str| attribute(&format!("calcext:{name}"));
                self.bar = BarSaid::new(&self.range, said);
                if self.bar.known() {
                    Read::Itself
                } else {
                    Read::None
                }
            }
            "calcext:formatting-entry" => {
                (self.bar).entry(|name| attribute(&format!("calcext:{name}")));
                if self.bar.known() {
                    Read::Whole
                } else {
                    Read::None
                }
            }
            "text:p" if self.in_cell => Read::Itself,
            "text:s" | "text:tab" | "text:line-break" if self.in_cell => Read::Whole,
            _ => Read::None,
        }
    }

    fn close(&mut self, element: &str) {
        match element {
            "table:table-row" => {
                self.row = self.row.saturating_add(self.rows);
                self.in_row = false;
            }
            "table:table-cell" | "table:covered-table-cell" => {
                self.col = self.col.saturating_add(self.cols);
                self.in_cell = false;
            }
            "table:table" => self.sheet.clear(),
            "calcext:conditional-format" => self.range.clear(),
            _ => {}
        }
    }

    fn attribute(&self, element: &str, attribute: &str) -> Read {
        match (element, attribute) {
            (_, "table:style-name" | "table:default-cell-style-name") => Read::Itself,
            ("table:table", "table:name" | "table:print-ranges" | "table:print")
            | ("calcext:conditional-format", "calcext:target-range-address")
            | (
                "calcext:data-bar",
                "calcext:min-length"
                | "calcext:max-length"
                | "calcext:gradient"
                | "calcext:show-value"
                | "calcext:axis-position"
                | "calcext:axis-color"
                | "calcext:positive-color"
                | "calcext:negative-color",
            )
            | (
                "table:table-column" | "table:table-row",
                "table:number-columns-repeated" | "table:number-rows-repeated" | "table:visibility",
            ) => Read::Whole,
            ("table:table-cell" | "table:covered-table-cell", attribute) => match attribute {
                "office:value-type"
                | "office:value"
                | "office:date-value"
                | "office:time-value"
                | "office:boolean-value"
                | "office:string-value"
                | "office:currency"
                | "calcext:value-type"
                | "table:formula"
                | "table:number-columns-repeated"
                | "table:number-columns-spanned"
                | "table:number-rows-spanned"
                | "table:number-matrix-columns-spanned"
                | "table:number-matrix-rows-spanned" => Read::Whole,
                _ => Read::None,
            },
            _ => Read::None,
        }
    }

    fn property(&self, path: &str, value: &str) -> bool {
        // A rule is the model's, and so is a number format.
        if path.starts_with("style:map") {
            return true;
        }
        let Some((_, property)) = path.rsplit_once('@') else {
            return false;
        };
        match property {
            "style:data-style-name"
            | "fo:background-color"
            | "style:vertical-align"
            | "fo:wrap-option"
            | "style:rotation-angle"
            | "fo:text-align"
            | "style:text-align-source"
            | "fo:margin-left"
            | "fo:font-weight"
            | "fo:font-style"
            | "fo:font-size"
            | "fo:color"
            | "style:text-underline-style"
            | "style:text-line-through-style"
            | "style:column-width"
            | "style:row-height"
            | "style:use-optimal-row-height"
            | "style:use-optimal-column-width"
            | "table:display"
            | "fo:border"
            | "fo:border-left"
            | "fo:border-right"
            | "fo:border-top"
            | "fo:border-bottom" => true,
            // What LibreOffice writes beside them to say nothing, or for the other scripts.
            "fo:break-before" => {
                let line = ["table-row-properties@", "table-column-properties@"];
                value == "auto" || value == "page" && line.iter().any(|of| path.contains(of))
            }
            "fo:break-after" => value == "auto",
            "style:repeat-content" => value == "false",
            "style:diagonal-bl-tr" | "style:diagonal-tl-br" | "style:rotation-align" => {
                value == "none"
            }
            other => {
                [
                    "fo:font",
                    "style:font-size",
                    "style:font-weight",
                    "style:font-style",
                ]
                .iter()
                .any(|start| other.starts_with(start))
                    && (other.ends_with("-asian") || other.ends_with("-complex"))
            }
        }
    }

    fn part(&self, _: &str) -> bool {
        false
    }

    fn place(&self) -> String {
        if !self.range.is_empty() {
            self.range.clone()
        } else if self.in_cell && self.count == 1 {
            a1::format(Some(&self.sheet), Pos::new(self.row, self.col))
        } else if self.in_row && !self.in_cell && self.count == 1 {
            format!("row {} on {}", self.row + 1, self.sheet)
        } else {
            self.sheet.clone()
        }
    }

    fn count(&self) -> i64 {
        self.count
    }
}
