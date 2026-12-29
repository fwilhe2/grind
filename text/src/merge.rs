// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Two versions of a text document made from one, merged block by block
//! ([`crate::App::merge_changes`], `doc/merge.md`).
//!
//! `theirs` keeps its blocks and their ids, so it saves over its own bytes; what `mine` changed is
//! put among them. A block names styles of its own file, so one brought over is given those of
//! `theirs` that say the same, and where there is none, or `mine` changed something the model does
//! not read ([`Unread`]), that is a clash about the document.

use grind_core::tr;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;

use grind_core::odf::{Meta, Read, Spelling, Unread, Vocabulary};
use grind_core::{Clash, Outcome, Side, Taken, choose, merge_meta, tr_later};

use crate::action::Action;
use crate::diff::{ALIKE, common, kind, similarity, words};
use crate::model::{Block, BlockId, Cell, Document, Run, coalesce};
use crate::odf::source::image_key;
use crate::style::{Origin, readable_name};
use crate::table_look::{Axis, same_shares};
use crate::{Error, Form, Result, loc};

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
    theirs: &mut Document,
    settle: Settle,
) -> Result<Merged> {
    if [base, mine, theirs]
        .iter()
        .any(|doc| doc.markdown.is_some())
    {
        return Err(Error::Refused(
            tr!("a Markdown file is text, which git and any merge tool combine line by line")
                .to_owned(),
        ));
    }
    // Read back from what they save, so that all are the documents their files say.
    let (base, _) = saved(base, None)?;
    let form = form_of(&base);
    let (mut mine, mine_file) = saved(mine, form)?;
    let (as_saved, theirs_file) = saved(theirs, form)?;

    let mut stale = stale_indexes(&base, &mine, &as_saved);
    let done = |instead: Option<Document>, stale| Merged {
        outcome: Outcome {
            clashes: Vec::new(),
            settled: true,
            changed: instead.is_some(),
            stale,
        },
        action: None,
        instead,
    };
    if mine_file == theirs_file {
        return Ok(done(None, Vec::new()));
    }
    let mine_left = left(&base, &mine, &mine_file)?;
    if mine_left.is_empty() && same(&base, &mine) {
        return Ok(done(None, stale));
    }
    let theirs_left = left(&base, &as_saved, &theirs_file)?;
    // Only mine changed: theirs says what base does, so what cannot be carried over need not be.
    if theirs_left.is_empty() && same(&base, &as_saved) && !mine_left.is_empty() {
        return Ok(done(Some(mine), Vec::new()));
    }
    if same(&as_saved, &mine) && unread(&mine_file)? == unread(&theirs_file)? {
        return Ok(done(None, stale));
    }

    let mut plan = plan(&base, &mine, &as_saved, theirs, settle);
    let mut clashes = Vec::new();
    let mut settled = true;
    let mut instead = None;
    let carried_already = mine_left.within(&theirs_left);
    if !carried_already || !plan.uncarried.is_empty() {
        let mut named = if carried_already {
            Vec::new()
        } else {
            mine_left.named()
        };
        named.append(&mut plan.uncarried);
        named.sort();
        named.dedup();
        let clash = Clash {
            at: "document".to_owned(),
            what: tr_later!("what a merge cannot carry").to_owned(),
            mine: named,
            theirs: theirs_left.named(),
        };
        let side = settle(&clash);
        clashes.push(clash);
        settled = side.is_some();
        // What is kept from a side that cannot be carried is kept by building on that side's file.
        if side == Some(Side::Mine) {
            let flipped = |clash: &Clash| settle(&clash.clone().flipped()).map(Side::other);
            let view = mine.clone();
            plan = self::plan(&base, &as_saved, &view, &mut mine, &flipped);
            plan.clashes = plan.clashes.into_iter().map(Clash::flipped).collect();
            stale.append(&mut plan.uncarried);
            instead = Some(mine);
        }
    }
    settled &= plan.settled;
    clashes.extend(plan.clashes);
    let changed = settled && (instead.is_some() || !plan.actions.is_empty());
    Ok(Merged {
        outcome: Outcome {
            clashes,
            settled,
            changed,
            stale,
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

fn left(base: &Document, side: &Document, file: &[u8]) -> Result<Left> {
    let mut out = Left {
        unread: Unread::default(),
        modelled: Vec::new(),
    };
    let mut made = base.clone();
    let plan = plan(base, side, base, &mut made, &|_| None);
    out.modelled = plan.uncarried;
    if made.apply(Action::Batch(plan.actions)).is_none() {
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
    out.modelled.extend(differing(&made, side));
    out.unread = unread(file)?.beyond(&unread(&bytes)?);
    Ok(out)
}

fn unread(file: &[u8]) -> Result<Unread> {
    Unread::of(file, Body::default())
}

fn same(one: &Document, other: &Document) -> bool {
    differing(one, other).is_empty()
}

/// Where `side` says something else than `base`, in words.
fn differing(base: &Document, side: &Document) -> Vec<String> {
    let plan = plan(base, side, base, &mut base.clone(), &|_| None);
    let mut named = plan.named;
    named.extend(plan.uncarried);
    named
}

/// Indexes that no longer list what the document says, or that `mine` made again.
fn stale_indexes(base: &Document, mine: &Document, theirs: &Document) -> Vec<String> {
    let entries = |doc: &Document| -> Vec<String> {
        let entries = doc.blocks.iter().filter(|block| block.generated.is_some());
        entries.map(Block::text).collect()
    };
    let headings = |doc: &Document| -> Vec<String> {
        let headings = doc.blocks.iter().filter(|b| b.outline_level().is_some());
        headings.map(Block::text).collect()
    };
    let (listed, mine_listed) = (entries(theirs), entries(mine));
    let remade = mine_listed != entries(base) && mine_listed != listed;
    if !listed.is_empty() && (remade || headings(mine) != headings(base)) {
        vec!["the table of contents is as it was, and wants updating".to_owned()]
    } else {
        Vec::new()
    }
}

/// What a merge moves as one: a block, a table, or an index made from the rest.
#[derive(Debug)]
struct Unit {
    blocks: Range<usize>,
    what: What,
    /// All it says, whatever its file calls its styles.
    key: String,
}

#[derive(Clone, Debug, PartialEq)]
enum What {
    Block,
    Table(String),
    Index,
}

/// One version, taken apart.
struct Version<'a> {
    doc: &'a Document,
    spelling: Option<Spelling>,
    keys: Vec<String>,
    units: Vec<Unit>,
}

fn spelling(doc: &Document) -> Option<Spelling> {
    Spelling::of(&doc.source.as_deref()?.bytes).ok()
}

impl<'a> Version<'a> {
    fn of(doc: &'a Document) -> Self {
        let spelling = spelling(doc);
        let keys: Vec<String> = (doc.blocks.iter())
            .map(|block| block_key(doc, spelling.as_ref(), block))
            .collect();
        let mut units: Vec<Unit> = Vec::new();
        let mut index = None;
        for (at, block) in doc.blocks.iter().enumerate() {
            let what = match (&block.generated, &block.cell) {
                (Some(_), _) => What::Index,
                (None, Some(cell)) => What::Table(cell.table.clone()),
                (None, None) => What::Block,
            };
            let generated = block.generated.as_ref().map(|generated| generated.index);
            match units.last_mut() {
                Some(unit) if what != What::Block && unit.what == what && generated == index => {
                    unit.blocks.end = at + 1;
                }
                _ => units.push(Unit {
                    blocks: at..at + 1,
                    what,
                    key: String::new(),
                }),
            }
            index = generated;
        }
        for unit in &mut units {
            unit.key = match &unit.what {
                What::Block => keys[unit.blocks.start].clone(),
                What::Table(name) => {
                    let look = doc.table_looks.get(name);
                    let rows = look.map(|look| &look.header_rows);
                    format!(
                        "{} heading {:?} columns {}",
                        keys[unit.blocks.clone()].join("\n"),
                        rows.filter(|rows| !rows.is_empty()),
                        shares(&columns(doc, name))
                    )
                }
                What::Index => {
                    let made = doc.blocks[unit.blocks.start].generated.as_deref();
                    let contents = made.and_then(|made| made.contents.as_ref());
                    let made = contents.map(|contents| (contents.levels, &contents.title));
                    format!("index {made:?}")
                }
            };
        }
        Version {
            doc,
            spelling,
            keys,
            units,
        }
    }

    fn blocks(&self, unit: usize) -> &'a [Block] {
        &self.doc.blocks[self.units[unit].blocks.clone()]
    }
}

fn columns(doc: &Document, table: &str) -> Vec<f64> {
    let look = doc.table_looks.get(table);
    let columns = look.map_or_default(|look| look.columns.clone());
    if same_shares(&columns, &[]) {
        Vec::new()
    } else {
        columns
    }
}

/// Column shares to what a file can tell apart.
fn shares(columns: &[f64]) -> String {
    let total: f64 = columns.iter().sum();
    let mut out = String::new();
    for share in columns {
        let _ = write!(out, "{:.1}% ", share / total * 100.0);
    }
    out
}

/// A named style, or what an automatic one says over it, and whether it breaks the page, which the
/// model holds apart.
fn style_key(doc: &Document, spelling: Option<&Spelling>, block: &Block) -> (String, bool) {
    let Some(name) = block.style.as_deref() else {
        return (String::new(), block.page_break);
    };
    let automatic = (doc.paragraph_styles.get(name)).filter(|style| style.automatic);
    let Some(style) = automatic else {
        return (readable_name(name), block.page_break);
    };
    let breaks = style.props.break_before.as_deref() == Some("page");
    let parent = style.parent.as_deref().map_or_default(readable_name);
    let said = spelling.and_then(|spelling| spelling.style(name));
    let own: Vec<&str> = said
        .unwrap_or_default()
        .split(';')
        .filter(|entry| {
            !(entry.is_empty()
                || entry.ends_with('=')
                || entry.starts_with('@')
                || (breaks && entry.ends_with("@fo:break-before=page")))
        })
        .collect();
    let key = match own[..] {
        [] => parent,
        _ => format!("{parent} [{}]", own.join(";")),
    };
    (key, block.page_break || breaks)
}

/// The numbers and ids an editor gives a note, which say nothing of their own.
fn counted(name: &str) -> bool {
    matches!(name, "text:id" | "text:note-citation")
}

fn run_key(spelling: Option<&Spelling>, run: &Run) -> String {
    let fragment = |xml: &str, beside| {
        let said = spelling.and_then(|spelling| spelling.fragment(xml, beside));
        said.unwrap_or_else(|| xml.to_owned())
    };
    match run {
        Run::Text { props, .. } => {
            let origin = props.origin.name().map(|name| {
                let said = spelling.and_then(|spelling| spelling.style(name));
                said.unwrap_or(name).to_owned()
            });
            let mut run = run.clone();
            if let Run::Text { props, .. } = &mut run {
                props.origin = Origin::default();
            }
            format!("{run:?} {origin:?}")
        }
        Run::Image { .. } => format!("image {:?}", image_key(run)),
        Run::Note(note) => match &note.xml {
            Some(xml) => fragment(xml, counted),
            None => format!("{:?} {:?} {:?}", note.endnote, note.label, note.paragraphs),
        },
        Run::Kept { xml, .. } => fragment(xml, |_| false),
        Run::Tab | Run::Break | Run::Bookmark { .. } => format!("{run:?}"),
    }
}

/// The start tags of the sections a block is in, outermost first.
fn section_path(doc: &Document, section: Option<usize>) -> Vec<&str> {
    let mut path = Vec::new();
    let mut at = section;
    while let Some(section) = at.and_then(|at| doc.sections.get(at)) {
        path.push(section.start.as_str());
        at = section.parent;
    }
    path.reverse();
    path
}

fn block_key(doc: &Document, spelling: Option<&Spelling>, block: &Block) -> String {
    let (style, breaks) = style_key(doc, spelling, block);
    // Runs that say the same are one, whatever their files call their styles.
    let mut runs = block.runs.clone();
    for run in &mut runs {
        if let Run::Text { props, .. } = run
            && let Some(name) = props.origin.name()
            && let Some(said) = spelling.and_then(|spelling| spelling.style(name))
        {
            props.origin = Origin::new(said);
        }
    }
    coalesce(&mut runs);
    let runs: Vec<String> = runs.iter().map(|run| run_key(spelling, run)).collect();
    format!(
        "{:?} {style:?} break {breaks} {:?} {:?} {runs:?}",
        block.kind,
        block.cell,
        section_path(doc, block.section)
    )
}

/// Which unit of `side` each of `base` is, and whether it went somewhere else.
fn matched(base: &Version, side: &Version) -> Vec<Option<(usize, bool)>> {
    let keys = |version: &Version| -> Vec<String> {
        version.units.iter().map(|unit| unit.key.clone()).collect()
    };
    let (old, new) = (keys(base), keys(side));
    let kept = common(&old, &new);
    let mut out: Vec<Option<(usize, bool)>> = vec![None; old.len()];
    let mut taken = vec![false; new.len()];
    for &(i, j) in &kept {
        out[i] = Some((j, false));
        taken[j] = true;
    }
    // Word for word somewhere else. An empty paragraph is no particular one.
    for i in 0..old.len() {
        let blank = base.blocks(i).iter().all(Block::is_empty);
        if out[i].is_none()
            && !blank
            && let Some(j) = (0..new.len()).find(|&j| !taken[j] && old[i] == new[j])
        {
            out[i] = Some((j, true));
            taken[j] = true;
        }
    }
    let (mut from_i, mut from_j) = (0, 0);
    for &(end_i, end_j) in kept.iter().chain([&(old.len(), new.len())]) {
        let gone: Vec<usize> = (from_i..end_i).filter(|&i| out[i].is_none()).collect();
        let came: Vec<usize> = (from_j..end_j).filter(|&j| !taken[j]).collect();
        let one_to_one = gone.len() == came.len()
            && (gone.iter().zip(&came)).all(|(&i, &j)| base.units[i].what == side.units[j].what);
        let mut next = 0;
        for (n, &i) in gone.iter().enumerate() {
            let found = if one_to_one {
                Some(n)
            } else {
                (next..came.len()).find(|&n| {
                    let (a, b) = (&base.units[i], &side.units[came[n]]);
                    a.what == b.what
                        && match a.what {
                            What::Table(_) | What::Index => true,
                            What::Block => {
                                let (a, b) = (&base.blocks(i)[0], &side.blocks(came[n])[0]);
                                let (a, b) = (a.text(), b.text());
                                similarity(&words(&a), &words(&b)) >= ALIKE
                            }
                        }
                })
            };
            if let Some(n) = found {
                out[i] = Some((came[n], false));
                next = n + 1;
            }
        }
        (from_i, from_j) = (end_i + 1, end_j + 1);
    }
    out
}

/// What a merge has to do to a document.
struct Plan {
    actions: Vec<Action>,
    clashes: Vec<Clash>,
    settled: bool,
    /// What the actions are about, for a person.
    named: Vec<String>,
    /// What could not be said in the other file.
    uncarried: Vec<String>,
}

/// A place in the merged document, in terms of the units it is made from.
struct Item {
    /// The unit of `theirs` here, whose blocks keep their ids.
    unit: Option<usize>,
    /// The unit of `base` it is.
    base: Option<usize>,
    says: Says,
    /// New here, or moved here, in `theirs`: what something of `mine` put in the same place is
    /// ordered against.
    fresh: bool,
}

enum Says {
    Theirs,
    Mine(usize),
    /// A table of theirs with some of its blocks, by number, taken from mine.
    Cells(usize, Vec<usize>),
}

struct Planner<'a> {
    base: Version<'a>,
    mine: Version<'a>,
    theirs: Version<'a>,
    settle: Settle<'a>,
    out: Plan,
}

/// What makes `onto`, whose saved form `theirs` is, the merged document.
fn plan(
    base: &Document,
    mine: &Document,
    theirs: &Document,
    onto: &mut Document,
    settle: Settle,
) -> Plan {
    let mut planner = Planner {
        base: Version::of(base),
        mine: Version::of(mine),
        theirs: Version::of(theirs),
        settle,
        out: Plan {
            actions: Vec::new(),
            clashes: Vec::new(),
            settled: true,
            named: Vec::new(),
            uncarried: Vec::new(),
        },
    };
    planner.blocks(onto);
    planner.document(onto);
    planner.out
}

impl Planner<'_> {
    fn clash(&mut self, at: String, what: &str, mine: Vec<String>, theirs: Vec<String>) -> Side {
        let clash = Clash {
            at,
            what: what.to_owned(),
            mine,
            theirs,
        };
        let side = (self.settle)(&clash);
        self.out.settled &= side.is_some();
        self.out.clashes.push(clash);
        side.unwrap_or(Side::Theirs)
    }

    /// The page and the document's properties.
    fn document(&mut self, onto: &Document) {
        let docs = [self.base.doc, self.mine.doc, self.theirs.doc];
        let [b, m, t] = docs.map(|doc| doc.page);
        let side = match choose(&b, &m, &t) {
            Taken::From(side) => side,
            Taken::Clash => {
                let said = |page| Vec::from([format!("{page:?}")]);
                self.clash(
                    "document".to_owned(),
                    tr_later!("page setup"),
                    said(m),
                    said(t),
                )
            }
        };
        if side == Side::Mine {
            self.out.named.push("the page setup".to_owned());
            self.out.actions.push(Action::SetPage { page: m });
        }
        let [b, m, t]: [Meta; 3] = docs.map(crate::meta_of);
        let mut open = Vec::new();
        let settle = self.settle;
        let changes = merge_meta(&b, &m, &t, &mut |clash| {
            let side = settle(&clash);
            open.push((clash, side.is_some()));
            side
        });
        for (clash, settled) in open {
            self.out.settled &= settled;
            self.out.clashes.push(clash);
        }
        if !changes.is_empty() {
            self.out.named.push("the document's properties".to_owned());
            self.out.actions.push(Action::SetMeta {
                meta: onto.meta.then(&changes),
            });
        }
    }

    fn blocks(&mut self, onto: &mut Document) {
        let mine_of = matched(&self.base, &self.mine);
        let theirs_of = matched(&self.base, &self.theirs);
        let mut base_of_mine: Vec<Option<usize>> = vec![None; self.mine.units.len()];
        let mut base_of_theirs: Vec<Option<(usize, bool)>> = vec![None; self.theirs.units.len()];
        for (i, (m, t)) in mine_of.iter().zip(&theirs_of).enumerate() {
            if let Some((j, _)) = m {
                base_of_mine[*j] = Some(i);
            }
            if let Some((j, moved)) = t {
                base_of_theirs[*j] = Some((i, *moved));
            }
        }
        let mut list: Vec<Item> = (base_of_theirs.iter().enumerate())
            .map(|(unit, base)| Item {
                unit: Some(unit),
                base: base.map(|(i, _)| i),
                says: Says::Theirs,
                fresh: base.is_none_or(|(_, moved)| moved),
            })
            .collect();

        // What of mine goes to the place it has there: moved, or back in where theirs took it out.
        let mut placed: HashSet<usize> = HashSet::new();
        let mut both_gone: BTreeSet<usize> = BTreeSet::new();
        for (i, (m, t)) in mine_of.iter().zip(&theirs_of).enumerate() {
            match (*m, *t) {
                (None, None) => {
                    both_gone.insert(i);
                }
                (None, Some((theirs, moved))) => {
                    if self.goes(i, theirs, moved) {
                        list.retain(|item| item.unit != Some(theirs));
                    }
                }
                (Some((mine, moved)), None) => {
                    let changed = self.mine.units[mine].key != self.base.units[i].key;
                    if (changed || moved) && self.index(i).is_none() {
                        let at = loc::format(self.mine.units[mine].blocks.start);
                        let shown = shown(self.mine.blocks(mine));
                        let what = what(&self.mine.units[mine]);
                        if self.clash(at, what, shown, Vec::new()) == Side::Mine {
                            placed.insert(mine);
                        }
                    }
                }
                (Some((mine, moved)), Some((theirs, their_moved))) => {
                    let says = self.says(i, mine, theirs);
                    if let Some(item) = list.iter_mut().find(|item| item.unit == Some(theirs)) {
                        item.says = says;
                    }
                    if moved && (!their_moved || self.moved_apart(mine, theirs)) {
                        placed.insert(mine);
                    }
                }
            }
        }
        self.place(&mut list, &base_of_mine, &placed, &both_gone);
        self.write(&list, onto);
    }

    /// The unit of the base as an index, which is made again and not merged.
    fn index(&self, unit: usize) -> Option<()> {
        (self.base.units[unit].what == What::Index).then_some(())
    }

    /// Whether a unit mine took out goes from theirs too.
    fn goes(&mut self, base: usize, theirs: usize, moved: bool) -> bool {
        if self.index(base).is_some() {
            let gone = "an index that was taken out".to_owned();
            self.out.uncarried.push(gone);
            return false;
        }
        let at = loc::format(self.theirs.units[theirs].blocks.start);
        let changed = self.theirs.units[theirs].key != self.base.units[base].key;
        let goes = !(changed || moved) || {
            let (what, shown) = (
                what(&self.theirs.units[theirs]),
                shown(self.theirs.blocks(theirs)),
            );
            self.clash(at.clone(), what, Vec::new(), shown) == Side::Mine
        };
        if goes {
            self.out.named.push(format!("{at}: taken out"));
        }
        goes
    }

    /// Whether what both moved goes where mine has it.
    fn moved_apart(&mut self, mine: usize, theirs: usize) -> bool {
        let before = |version: &Version, unit: usize| {
            unit.checked_sub(1)
                .map(|unit| version.units[unit].key.clone())
        };
        if before(&self.mine, mine) == before(&self.theirs, theirs) {
            return false;
        }
        let place = |version: &Version, unit: usize| {
            let text = match unit.checked_sub(1) {
                Some(before) => format!("after: {}", shown(version.blocks(before)).join(" ")),
                None => "at the start".to_owned(),
            };
            vec![text]
        };
        let at = loc::format(self.theirs.units[theirs].blocks.start);
        let (mine, theirs) = (place(&self.mine, mine), place(&self.theirs, theirs));
        self.clash(at, tr_later!("place"), mine, theirs) == Side::Mine
    }

    /// What a unit both have says.
    fn says(&mut self, base: usize, mine: usize, theirs: usize) -> Says {
        let keys = [
            &self.base.units[base].key,
            &self.mine.units[mine].key,
            &self.theirs.units[theirs].key,
        ];
        let taken = choose(keys[0], keys[1], keys[2]);
        if taken == Taken::From(Side::Theirs) {
            return Says::Theirs;
        }
        let at = loc::format(self.theirs.units[theirs].blocks.start);
        if self.index(base).is_some() {
            let what = "an index made another way".to_owned();
            self.out.uncarried.push(what);
            return Says::Theirs;
        }
        let units = [
            (&self.base, base),
            (&self.mine, mine),
            (&self.theirs, theirs),
        ];
        let shape = |(version, unit): (&Version, usize)| -> Vec<Option<Cell>> {
            let blocks = version.blocks(unit).iter();
            blocks.map(|block| block.cell.clone()).collect()
        };
        let table = matches!(self.theirs.units[theirs].what, What::Table(_));
        let [b, m, t] = units.map(shape);
        if table && b == m && b == t {
            return self.cells(base, mine, theirs);
        }
        let side = match taken {
            Taken::From(side) => side,
            Taken::Clash => {
                let (m, t) = (self.mine.blocks(mine), self.theirs.blocks(theirs));
                let (what, m, t) = compared(what(&self.theirs.units[theirs]), m, t);
                self.clash(at.clone(), what, m, t)
            }
        };
        if side == Side::Theirs {
            return Says::Theirs;
        }
        self.out.named.push(at);
        Says::Mine(mine)
    }

    /// A table all three have the same cells of, cell by cell.
    fn cells(&mut self, base: usize, mine: usize, theirs: usize) -> Says {
        let [b, m, t] = [
            self.base.units[base].blocks.start,
            self.mine.units[mine].blocks.start,
            self.theirs.units[theirs].blocks.start,
        ];
        let mut from_mine = Vec::new();
        for n in 0..self.theirs.units[theirs].blocks.len() {
            let at = loc::format(t + n);
            let taken = choose(
                &self.base.keys[b + n],
                &self.mine.keys[m + n],
                &self.theirs.keys[t + n],
            );
            let side = match taken {
                Taken::From(side) => side,
                Taken::Clash => {
                    let (mine, theirs) = (&self.mine.doc.blocks, &self.theirs.doc.blocks);
                    let (mine, theirs) = (&mine[m + n..=m + n], &theirs[t + n..=t + n]);
                    let (what, mine, theirs) = compared(tr_later!("table cell"), mine, theirs);
                    self.clash(at.clone(), what, mine, theirs)
                }
            };
            if side == Side::Mine {
                self.out.named.push(at);
                from_mine.push(n);
            }
        }
        let What::Table(table) = self.theirs.units[theirs].what.clone() else {
            return Says::Cells(mine, from_mine);
        };
        let docs = [self.base.doc, self.mine.doc, self.theirs.doc];
        let at = format!("table {table}");
        let [b, m, t] = docs.map(|doc| {
            let look = doc.table_looks.get(&table);
            look.map_or_default(|look| look.header_rows.clone())
        });
        let side = match choose(&b, &m, &t) {
            Taken::From(side) => side,
            Taken::Clash => {
                let said = |rows: &BTreeSet<u32>| Vec::from([format!("{} rows", rows.len())]);
                self.clash(at.clone(), tr_later!("heading rows"), said(&m), said(&t))
            }
        };
        if side == Side::Mine {
            self.out.named.push(format!("{at}: heading rows"));
            let table = table.clone();
            let action = Action::SetHeaderRows { table, rows: m };
            self.out.actions.push(action);
        }
        let of = docs.map(|doc| columns(doc, &table));
        let [b, m, t] = of.each_ref().map(|columns| shares(columns));
        let side = match choose(&b, &m, &t) {
            Taken::From(side) => side,
            Taken::Clash => self.clash(at.clone(), tr_later!("column widths"), vec![m], vec![t]),
        };
        if side == Side::Mine {
            self.out.named.push(format!("{at}: column widths"));
            let [_, columns, _] = of;
            let action = Action::SetTableColumns { table, columns };
            self.out.actions.push(action);
        }
        Says::Cells(mine, from_mine)
    }

    /// Put what is new or moved in mine where it is there: after what it comes after.
    fn place(
        &mut self,
        list: &mut Vec<Item>,
        base_of_mine: &[Option<usize>],
        placed: &HashSet<usize>,
        both_gone: &BTreeSet<usize>,
    ) {
        let mut run: Vec<Item> = Vec::new();
        // The unit of the base the run comes after, and the one it comes before.
        let mut after: Option<usize> = None;
        for (mine, &base) in base_of_mine.iter().enumerate() {
            let Some(base) = base else {
                if self.mine.units[mine].what == What::Index {
                    self.out.uncarried.push("a new index".to_owned());
                    continue;
                }
                run.push(Item {
                    unit: None,
                    base: None,
                    says: Says::Mine(mine),
                    fresh: false,
                });
                continue;
            };
            let at = list.iter().position(|item| item.base == Some(base));
            if placed.contains(&mine) {
                let item = at.map(|at| list.remove(at));
                run.push(item.map_or(
                    Item {
                        unit: None,
                        base: Some(base),
                        says: Says::Mine(mine),
                        fresh: false,
                    },
                    |item| Item {
                        fresh: false,
                        ..item
                    },
                ));
            } else if at.is_some() {
                self.put(list, std::mem::take(&mut run), after..Some(base), both_gone);
                after = Some(base);
            }
        }
        self.put(list, run, after..None, both_gone);
    }

    fn put(
        &mut self,
        list: &mut Vec<Item>,
        run: Vec<Item>,
        between: Range<Option<usize>>,
        both_gone: &BTreeSet<usize>,
    ) {
        if run.is_empty() {
            return;
        }
        let after = between.start;
        let from = after
            .and_then(|base| list.iter().position(|item| item.base == Some(base)))
            .map_or(0, |at| at + 1);
        let beside = list[from..].iter().take_while(|item| item.fresh).count();
        let to = from + beside;
        let keys = |planner: &Self, items: &[Item]| -> Vec<String> {
            items.iter().map(|item| planner.key(item)).collect()
        };
        let (mine, theirs) = (keys(self, &run), keys(self, &list[from..to]));
        let new = |items: &[Item]| items.iter().all(|item| item.base.is_none());
        let mut at = from;
        if beside > 0 {
            if new(&run) && new(&list[from..to]) {
                if mine == theirs {
                    return;
                }
                // Two rewritings of what both took out, or one addition with an edit in it, are
                // two versions of one thing; else each is its own and both stay.
                let rewritten = both_gone.iter().any(|gone| {
                    after.is_none_or(|after| after < *gone)
                        && between.end.is_none_or(|before| *gone < before)
                });
                if rewritten || mine.iter().any(|key| theirs.contains(key)) {
                    let texts = |planner: &Self, items: &[Item]| -> Vec<String> {
                        items.iter().flat_map(|item| planner.shown(item)).collect()
                    };
                    let place = list[from]
                        .unit
                        .map_or(0, |unit| self.theirs.units[unit].blocks.start);
                    let said = (texts(self, &run), texts(self, &list[from..to]));
                    if self.clash(loc::format(place), tr_later!("added text"), said.0, said.1)
                        == Side::Theirs
                    {
                        return;
                    }
                    list.drain(from..to);
                } else if theirs < mine {
                    at = to;
                }
            } else if theirs < mine {
                at = to;
            }
        }
        for item in &run {
            let moved = if item.unit.is_some() {
                "moved"
            } else {
                "added"
            };
            let text = self.shown(item).join(" ");
            self.out.named.push(format!("{moved}: {text}"));
        }
        list.splice(at..at, run);
    }

    fn key(&self, item: &Item) -> String {
        match (&item.says, item.unit) {
            (Says::Mine(mine), _) => self.mine.units[*mine].key.clone(),
            (_, Some(theirs)) => self.theirs.units[theirs].key.clone(),
            _ => String::new(),
        }
    }

    fn shown(&self, item: &Item) -> Vec<String> {
        match (&item.says, item.unit) {
            (Says::Mine(mine), _) => shown(self.mine.blocks(*mine)),
            (_, Some(theirs)) => shown(self.theirs.blocks(theirs)),
            _ => Vec::new(),
        }
    }

    /// The actions that make `onto` the blocks of `list`.
    fn write(&mut self, list: &[Item], onto: &mut Document) {
        let now: Vec<Block> = onto.blocks.clone();
        let mut carrier = Carrier::new(&self.mine, onto);
        let mut blocks: Vec<Block> = Vec::with_capacity(now.len());
        for item in list {
            let own = item.unit.map(|unit| self.theirs.units[unit].blocks.clone());
            let own = own.map_or_default(|own| &now[own]);
            match &item.says {
                Says::Theirs => blocks.extend_from_slice(own),
                Says::Cells(mine, cells) => {
                    let mine = self.mine.blocks(*mine);
                    for (n, block) in own.iter().enumerate() {
                        blocks.push(if cells.contains(&n) {
                            carrier.carry(&mine[n], Some(block))
                        } else {
                            block.clone()
                        });
                    }
                }
                Says::Mine(mine) => {
                    let (unit, said) = (&self.mine.units[*mine], self.mine.blocks(*mine));
                    if let What::Table(table) = &unit.what {
                        blocks.extend(carrier.table(table, said, own));
                    } else {
                        let carried = said.iter().map(|block| carrier.carry(block, own.first()));
                        blocks.extend(carried);
                    }
                }
            }
        }
        if blocks.is_empty() {
            blocks.push(Block::new(
                carrier.onto.next_id(),
                crate::BlockKind::Paragraph,
            ));
        }
        self.out.uncarried.append(&mut carrier.uncarried);
        self.out.actions.append(&mut carrier.actions);
        self.out.actions.extend(changes(&now, blocks));
    }
}

/// The actions that turn `was` into `now`: a block that stays keeps its element in the file.
fn changes(was: &[Block], now: Vec<Block>) -> Vec<Action> {
    let ids = |blocks: &[Block]| -> Vec<BlockId> { blocks.iter().map(|block| block.id).collect() };
    let stays = common(&ids(was), &ids(&now));
    let old: HashSet<usize> = stays.iter().map(|(i, _)| *i).collect();
    let new: HashMap<usize, usize> = stays.into_iter().map(|(i, j)| (j, i)).collect();
    let gone = (0..was.len()).rev().filter(|i| !old.contains(i));
    let mut out: Vec<Action> = gone.map(|index| Action::RemoveBlock { index }).collect();
    for (index, block) in now.into_iter().enumerate() {
        match new.get(&index) {
            None => {
                // One that moves goes back in as it was and is then changed: a block put back under
                // its id counts as the file's own.
                let was = was.iter().find(|was| was.id == block.id);
                let changed = was.filter(|was| **was != block).cloned();
                let (first, then) = match changed {
                    Some(was) => (was, Some(block)),
                    None => (block, None),
                };
                out.push(Action::InsertBlock {
                    index,
                    block: Box::new(first),
                });
                out.extend(then.map(|block| Action::SetBlock {
                    index,
                    block: Box::new(block),
                }));
            }
            Some(&i) if was[i] != block => out.push(Action::SetBlock {
                index,
                block: Box::new(block),
            }),
            Some(_) => {}
        }
    }
    out
}

fn what(unit: &Unit) -> &'static str {
    match unit.what {
        What::Block => tr_later!("text"),
        What::Table(_) => tr_later!("table"),
        What::Index => tr_later!("index"),
    }
}

fn shown(blocks: &[Block]) -> Vec<String> {
    blocks.iter().map(Block::text).collect()
}

/// Two versions for a person: their text, and where that is the same, how they look.
fn compared(
    what: &'static str,
    mine: &[Block],
    theirs: &[Block],
) -> (&'static str, Vec<String>, Vec<String>) {
    let (m, t) = (shown(mine), shown(theirs));
    if m != t {
        return (what, m, t);
    }
    let look = |blocks: &[Block]| {
        let one = |block: &Block| {
            let mut said = vec![kind(block)];
            said.extend(block.style.as_deref().map(readable_name));
            for run in &block.runs {
                if let Run::Text {
                    style, props, href, ..
                } = run
                {
                    said.extend(style.clone());
                    said.push(props.attributes().trim().to_owned());
                    said.extend(href.clone());
                }
            }
            said.retain(|said| !said.is_empty());
            format!("{} ({})", block.text(), said.join(", "))
        };
        blocks.iter().map(one).collect()
    };
    (tr_later!("formatting"), look(mine), look(theirs))
}

/// Brings blocks of one document into another, whose file calls its styles something else.
struct Carrier<'a> {
    from: &'a Version<'a>,
    onto: &'a mut Document,
    spelling: Option<Spelling>,
    /// The automatic paragraph styles of `onto`, by what they say, and of its runs.
    paragraphs: HashMap<String, String>,
    runs: HashMap<String, String>,
    actions: Vec<Action>,
    uncarried: Vec<String>,
}

impl<'a> Carrier<'a> {
    fn new(from: &'a Version<'a>, onto: &'a mut Document) -> Self {
        let spelling = spelling(onto);
        let by_saying = |mut names: Vec<&String>| -> HashMap<String, String> {
            names.sort_unstable();
            let mut out = HashMap::new();
            for name in names {
                if let Some(said) = spelling.as_ref().and_then(|spelling| spelling.style(name)) {
                    out.entry(said.to_owned()).or_insert_with(|| name.clone());
                }
            }
            out
        };
        let automatic = onto
            .paragraph_styles
            .iter()
            .filter(|(_, style)| style.automatic);
        let paragraphs = by_saying(automatic.map(|(name, _)| name).collect());
        let styles = onto
            .source
            .as_deref()
            .map(|source| source.styles.as_slice());
        let runs = by_saying(styles.unwrap_or_default().iter().map(|s| &s.name).collect());
        Carrier {
            from,
            onto,
            spelling,
            paragraphs,
            runs,
            actions: Vec::new(),
            uncarried: Vec::new(),
        }
    }

    fn cannot(&mut self, block: &Block, what: &str) {
        let text: String = block.text().chars().take(40).collect();
        self.uncarried.push(format!("{what} of “{text}”"));
    }

    /// `block` as `onto` would have it, in the place of `old`.
    fn carry(&mut self, block: &Block, old: Option<&Block>) -> Block {
        let mut out = block.clone();
        out.id = old.map_or_else(|| self.onto.next_id(), |old| old.id);
        self.paragraph_style(&mut out, old);
        self.section(&mut out, old);
        let from = self.from.spelling.as_ref();
        let olds: Vec<(String, &Run)> = (old.into_iter().flat_map(|old| &old.runs))
            .map(|run| (run_key(self.spelling.as_ref(), run), run))
            .collect();
        for run in &mut out.runs {
            let key = run_key(from, run);
            let origin = match run {
                Run::Text { props, .. } => {
                    let Some(name) = props.origin.name() else {
                        continue;
                    };
                    let said = from.and_then(|from| from.style(name)).unwrap_or(name);
                    let here = self.runs.get(said).cloned();
                    props.origin = here.as_deref().map_or_default(Origin::new);
                    here.is_some()
                }
                Run::Note(_) | Run::Kept { .. } | Run::Image { .. } => {
                    // The one already here says the same, in this file's words.
                    if let Some((_, old)) = olds.iter().find(|(old, _)| *old == key) {
                        *run = (*old).clone();
                        continue;
                    }
                    match run {
                        Run::Note(note) if note.xml.is_some() && note.plain => {
                            // Its id may be another note's here.
                            (note.xml, note.id) = (None, None);
                            note.paragraphs.iter().all(|paragraph| {
                                let style = paragraph.style.as_deref();
                                let declared = style.map(|s| self.onto.paragraph_styles.get(s));
                                declared.is_none_or(|s| s.is_some_and(|s| !s.automatic))
                            })
                        }
                        Run::Note(note) => note.xml.is_none(),
                        Run::Kept { .. } => run_key(self.spelling.as_ref(), run) == key,
                        _ => true,
                    }
                }
                Run::Tab | Run::Break | Run::Bookmark { .. } => true,
            };
            if !origin {
                let text: String = block.text().chars().take(40).collect();
                self.uncarried.push(format!("the formatting of “{text}”"));
            }
        }
        coalesce(&mut out.runs);
        out
    }

    fn paragraph_style(&mut self, block: &mut Block, old: Option<&Block>) {
        let from = self.from;
        let Some(name) = block.style.clone() else {
            return;
        };
        let automatic = from.doc.paragraph_styles.get(&name).filter(|s| s.automatic);
        let Some(style) = automatic else {
            return;
        };
        let theirs = style_key(from.doc, from.spelling.as_ref(), block);
        if let Some(old) = old
            && style_key(self.onto, self.spelling.as_ref(), old) == theirs
        {
            (block.style, block.page_break) = (old.style.clone(), old.page_break);
            return;
        }
        let said = from
            .spelling
            .as_ref()
            .and_then(|spelling| spelling.style(&name));
        if let Some(here) = said.and_then(|said| self.paragraphs.get(said)) {
            block.style = Some(here.clone());
            return;
        }
        // One that only breaks the page is said without it.
        let parent = style.parent.clone();
        let own = theirs.0 != parent.as_deref().map_or_default(readable_name);
        (block.style, block.page_break) = (parent, theirs.1);
        if own {
            self.cannot(block, "the paragraph formatting");
        }
    }

    fn section(&mut self, block: &mut Block, old: Option<&Block>) {
        let path = section_path(self.from.doc, block.section);
        if let Some(old) = old
            && section_path(self.onto, old.section) == path
        {
            block.section = old.section;
            return;
        }
        if path.is_empty() {
            return;
        }
        let here = (0..self.onto.sections.len())
            .find(|&section| section_path(self.onto, Some(section)) == path);
        block.section = here;
        if here.is_none() {
            self.cannot(block, "the section");
        }
    }

    /// The table called `name` in `from`, over the one of `old` where there is one.
    fn table(&mut self, name: &str, blocks: &[Block], old: &[Block]) -> Vec<Block> {
        let from = self.from.doc;
        let mut look = from.table_looks.get(name).cloned().unwrap_or_default();
        look.lines = None;
        let taken = |onto: &Document, name: &str| {
            onto.table_looks.contains_key(name)
                || onto
                    .blocks
                    .iter()
                    .any(|b| b.cell.as_ref().is_some_and(|c| c.table == name))
        };
        let mut called = name.to_owned();
        if old.is_empty() {
            let mut n = 1;
            while taken(self.onto, &called)
                || self.actions.iter().any(
                    |action| matches!(action, Action::SetTable { table, .. } if *table == called),
                )
            {
                called = format!("Table{n}");
                n += 1;
            }
        } else if let Some(own) = self.onto.table_looks.get(name) {
            // The rows and columns there were keep their looks, and a new one looks like the one
            // above or before it, as one put in does.
            let mut own = own.clone();
            for axis in [Axis::Rows, Axis::Columns] {
                let (was, now) = (lines(old, axis), lines(blocks, axis));
                if was.len() == now.len() {
                    continue;
                }
                let kept: HashMap<usize, usize> = common(&was, &now)
                    .into_iter()
                    .map(|(i, j)| (j, i))
                    .collect();
                let mut like = 0;
                let lines: Vec<(u32, bool)> = (0..now.len())
                    .map(|at| match kept.get(&at) {
                        Some(&old) => {
                            like = old as u32;
                            (like, false)
                        }
                        None => (like, true),
                    })
                    .collect();
                own.set_lines(axis, &lines, false);
            }
            own.columns.clone_from(&look.columns);
            own.header_rows.clone_from(&look.header_rows);
            look = own;
        }
        self.actions.push(Action::SetTable {
            table: called.clone(),
            look: Some(Box::new(look)),
            name: "Merge",
        });
        // A cell that says what one here does is that one, wherever it is now.
        let mut here: Vec<(String, &Block)> = old
            .iter()
            .map(|block| (cell_key(self.onto, self.spelling.as_ref(), block), block))
            .collect();
        blocks
            .iter()
            .map(|block| {
                let key = cell_key(from, self.from.spelling.as_ref(), block);
                let own = here.iter().position(|(said, _)| *said == key);
                let mut out = match own.map(|at| here.remove(at).1) {
                    Some(own) => own.clone(),
                    None => self.carry(block, None),
                };
                out.cell.clone_from(&block.cell);
                if let Some(cell) = &mut out.cell {
                    cell.table.clone_from(&called);
                }
                out
            })
            .collect()
    }
}

fn cell_key(doc: &Document, spelling: Option<&Spelling>, block: &Block) -> String {
    let nowhere = Block {
        cell: None,
        ..block.clone()
    };
    block_key(doc, spelling, &nowhere)
}

/// What each row, or column, of a table says.
fn lines(blocks: &[Block], axis: Axis) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for block in blocks {
        let Some(cell) = &block.cell else {
            continue;
        };
        let end = (
            cell.row + cell.rows_spanned.max(1),
            cell.column + cell.columns_spanned.max(1),
        );
        let (at, across) = axis.turn((cell.row, cell.column));
        let (end, _) = axis.turn(end);
        if out.len() < end as usize {
            out.resize(end as usize, String::new());
        }
        let _ = writeln!(out[at as usize], "{across}: {}", block.text());
    }
    out
}

/// What the model reads of a text document's body (`crate::odf::read`).
#[derive(Default)]
struct Body {
    /// How many blocks were opened.
    blocks: usize,
    /// How many elements of an index are open, the index among them: it is made from the rest.
    index: usize,
    tables: usize,
    count: i64,
}

impl Vocabulary for Body {
    fn open(&mut self, element: &str, attribute: &dyn Fn(&str) -> Option<String>) -> Read {
        let repeated = |name: &str| -> i64 {
            let count = attribute(name).and_then(|n| n.trim().parse().ok());
            count.unwrap_or(1).clamp(1, 1024)
        };
        self.count = 1;
        if self.index > 0 {
            // Its entries count as blocks and say nothing of their own.
            return match element {
                "text:p" | "text:h" => {
                    self.blocks += 1;
                    Read::Whole
                }
                "text:index-body" | "text:index-title" | "text:section" => {
                    self.index += 1;
                    Read::Itself
                }
                _ => Read::Whole,
            };
        }
        match element {
            "office:text" | "text:section" | "text:list" | "text:list-item" | "text:list-header" | "text:span" | "text:a" | "text:note" | "table:table-row" | "table:table-header-rows" | "table:table-rows" | "table:table-columns" | "table:table-header-columns" => Read::Itself,
            "text:p" | "text:h" => {
                self.blocks += 1;
                Read::Itself
            }
            "text:s"
            | "text:tab"
            | "text:line-break"
            | "text:bookmark"
            | "text:bookmark-start"
            | "text:soft-page-break"
 // Counted, not written.
 | "text:note-citation" => Read::Whole,
            "table:table" => {
                self.tables += 1;
                if self.tables == 1 {
                    Read::Itself
                } else {
                    Read::Inside
                }
            }
            "table:table-cell" | "table:covered-table-cell" | "table:table-column" => {
                self.count = repeated("table:number-columns-repeated");
                Read::Itself
            }
            _ if element.ends_with("-index")
                || matches!(element, "text:table-of-content" | "text:bibliography") =>
            {
                self.index += 1;
                Read::Itself
            }
            _ => Read::None,
        }
    }

    fn close(&mut self, element: &str) {
        match element {
            "table:table" => self.tables = self.tables.saturating_sub(1),
            _ if self.index > 0 => self.index -= 1,
            _ => {}
        }
    }

    fn attribute(&self, element: &str, attribute: &str) -> Read {
        if self.index > 0 {
            return Read::Whole;
        }
        match (element, attribute) {
            ("table:table-cell" | "table:covered-table-cell", _)
                if attribute.ends_with("-spanned") || attribute.ends_with("-repeated") =>
            {
                Read::Whole
            }
            ("table:table-column", "table:number-columns-repeated")
            | ("table:table", "table:name")
            | ("text:h", "text:outline-level")
            | ("text:note", "text:id" | "text:note-class")
            | ("text:a", "xlink:href" | "xlink:type") => Read::Whole,
            (_, "text:style-name" | "table:style-name") => Read::Itself,
            _ => Read::None,
        }
    }

    fn property(&self, path: &str, value: &str) -> bool {
        // A named style, which a block and a run hold.
        if path == "text:style-name" {
            return true;
        }
        let Some((_, property)) = path.rsplit_once('@') else {
            return false;
        };
        match property {
            "style:parent-style-name" | "style:column-width" | "style:rel-column-width" => true,
            "fo:break-before" => value == "page" || value == "auto",

            _ => path.contains("style:text-properties@") && crate::odf::read_of_a_run(property),
        }
    }

    fn part(&self, _: &str) -> bool {
        false
    }

    fn place(&self) -> String {
        match self.blocks {
            0 => String::new(),
            n => loc::format(n - 1),
        }
    }

    fn count(&self) -> i64 {
        self.count
    }
}
