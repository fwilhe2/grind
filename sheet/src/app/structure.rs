// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a sheet has besides its cells' values: an autofilter, merges, checkboxes, comments,
//! conditional formats, and tables.

use crate::a1;
use crate::bar::DataBar;
use crate::filter::Picker;
use crate::validation::{self, Accepts, Validation};
use crate::{
    Action, App, CellValue, Checkbox, Comment, Error, Filter, Hyperlink, MAX_COLS, MAX_ROWS, Pos,
    RecalcMode, Result, Sheet, apply_batch, chart, checkbox_state, commit, formula, model, rule,
    sort, table_format,
};
use grind_core::tr;

impl App {
    /// What one cell reads and what reads it, `depth` levels deep: Trace Dependencies.
    pub fn dependencies(
        &self,
        sheet: usize,
        pos: Pos,
        depth: usize,
    ) -> Result<crate::graph::Dependencies> {
        let state = self.state.read().unwrap();
        state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(self
            .refs(&state.doc)
            .dependencies(crate::formula::eval::Address::new(sheet, pos), depth))
    }

    /// What in a formula's direct cell references made its error: the first referenced text cell
    /// whose value the trace shows participating in the failed evaluation.
    #[must_use]
    pub fn error_cause(&self, sheet: usize, pos: Pos) -> Option<ErrorCause> {
        use crate::formula::trace::CameTo;

        let formula = self.input_text(sheet, pos).ok()?;
        self.formula(sheet, pos).ok().flatten()?;
        let trace = self
            .trace(
                sheet,
                pos,
                &formula,
                &crate::formula::trace::Overlay::default(),
            )
            .ok()?;
        if !matches!(trace.value, crate::formula::value::Value::Error(_)) {
            return None;
        }
        trace.rows().into_iter().find_map(|(_, node)| {
            let CameTo::Value(crate::formula::value::Value::Text(text)) = &node.came_to else {
                return None;
            };
            let reference = crate::a1::parse(formula.get(node.range.clone())?).ok()?;
            let (cause_sheet, start, end) = crate::a1::resolve_in(self, sheet, &reference).ok()?;
            (start == end).then(|| ErrorCause {
                sheet: cause_sheet,
                pos: start,
                reason: format!("is text: {text:?}"),
            })
        })
    }

    /// Set — or with `None`, remove — a sheet's autofilter (§9.4), one per sheet, replaced rather
    /// than merged. The hidden rows are derived, not stored ([`crate::filter`]), so a value edit
    /// changes them at once. A field that keeps no value is refused: it would hide every row, and
    /// a file has no way to say it. So is changing one that holds a condition not read
    /// ([`Filter::unread`]), which would be written without it.
    pub fn set_filter(&self, sheet: usize, filter: Option<Filter>) -> Result<()> {
        if filter
            .as_ref()
            .is_some_and(|f| f.keep.values().any(std::collections::BTreeSet::is_empty))
        {
            return Err(Error::BadSheet(
                tr!("Keep at least one value, or clear the filter to show every row").to_owned(),
            ));
        }
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            if let Some(filter) = &filter
                && s.filter() != Some(filter)
                && let Some(lost) = filter.unread_said()
            {
                return Err(grind_core::Error::WouldLose(vec![lost]).into());
            }
            let inverse = state
                .doc
                .apply(Action::SetFilter {
                    sheet,
                    filter: filter.map(Box::new),
                })
                .ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(())
        })
    }

    /// Merge the rectangle `start..=end` into one cell drawn with the top-left cell's value and
    /// look (rng:16102). Merges it overlaps are taken away in the same undo step. The other cells
    /// keep what they hold, out of sight, as LibreOffice keeps it, and unmerging shows it again.
    /// Returns whether anything changed. One cell is refused, and so is covering the first cell of an
    /// array formula, which a file can only say on a cell that shows (rng:16102).
    pub fn merge(&self, sheet: usize, start: Pos, end: Pos) -> Result<bool> {
        let (anchor, span) = model::Span::between(start, end);
        if span.is_single() {
            return Err(Error::BadSheet(tr!("one cell is no merge").to_owned()));
        }
        let last = span.end(anchor);
        if last.row >= MAX_ROWS || last.col >= MAX_COLS {
            return Err(Error::BadSheet(
                tr!("a merge may not reach past the sheet").to_owned(),
            ));
        }
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let replaced = s.merges_within(anchor, last);
            if replaced == [(anchor, span)] {
                return Ok(false);
            }
            let arrays = s.matrices_within(anchor, last);
            if let Some((first, array)) = (arrays.iter()).find(|(first, _)| {
                *first != anchor && first.row >= anchor.row && first.col >= anchor.col
            }) {
                return Err(Error::BadSheet(tr!("the array formula in {start}:{end} would be covered; clear it to merge these cells", start = a1::format(None, *first), end = a1::format(None, array.end(*first)))));
            }
            let mut actions: Vec<Action> = replaced
                .iter()
                .map(|(other, _)| Action::SetMerge {
                    sheet,
                    anchor: *other,
                    span: None,
                })
                .collect();
            actions.push(Action::SetMerge {
                sheet,
                anchor,
                span: Some(span),
            });
            apply_batch(state, sheet, actions)?;
            Ok(true)
        })
    }

    /// Take away every merge overlapping `start..=end`, as one undo step; returns how many (zero
    /// is fine).
    pub fn unmerge(&self, sheet: usize, start: Pos, end: Pos) -> Result<usize> {
        let (anchor, span) = model::Span::between(start, end);
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let actions = s
                .merges_within(anchor, span.end(anchor))
                .into_iter()
                .map(|(other, _)| Action::SetMerge {
                    sheet,
                    anchor: other,
                    span: None,
                })
                .collect();
            apply_batch(state, sheet, actions)
        })
    }

    /// Every merged range on a sheet, as its top-left and bottom-right cells.
    pub fn merges(&self, sheet: usize) -> Result<Vec<(Pos, Pos)>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.merges().map(|(a, span)| (a, span.end(a))).collect())
    }

    /// The merged range `pos` is part of, as its top-left and bottom-right cells.
    pub fn merge_at(&self, sheet: usize, pos: Pos) -> Result<Option<(Pos, Pos)>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.merge_at(pos).map(|(a, span)| (a, span.end(a))))
    }

    /// Put a checkbox in `pos`, or with `None` remove it (`doc/ods-format.md` §3.5), as one undo
    /// step. The linked cell is not touched.
    pub fn set_checkbox(&self, sheet: usize, pos: Pos, checkbox: Option<Checkbox>) -> Result<()> {
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            if s.checkbox(pos) == checkbox.as_ref() {
                return Ok(());
            }
            self::apply_batch(
                state,
                sheet,
                vec![Action::SetCheckbox {
                    sheet,
                    pos,
                    checkbox: checkbox.map(Box::new),
                }],
            )
            .map(|_| ())
        })
    }

    /// Put a comment on `pos`, or with `None` remove it (`doc/ods-format.md` §3.9), as one undo
    /// step. One that says nothing, or whose date is not a moment ([`Comment::is_date`]), is
    /// refused.
    pub fn set_comment(&self, sheet: usize, pos: Pos, comment: Option<Comment>) -> Result<()> {
        let comment = comment.map(Comment::storable);
        if let Some(comment) = &comment {
            if comment.text.is_empty() {
                return Err(Error::BadSheet(tr!("a comment needs some text").to_owned()));
            }
            if let Some(date) = comment.date.as_deref().filter(|d| !Comment::is_date(d)) {
                return Err(Error::BadSheet(tr!(
                    "\"{date}\" is not a date and time: write it like 2026-03-04T09:30:00",
                    date = date
                )));
            }
        }
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            if s.comment(pos) == comment.as_ref() {
                return Ok(());
            }
            self::apply_batch(
                state,
                sheet,
                vec![Action::SetComment {
                    sheet,
                    pos,
                    comment: comment.map(std::sync::Arc::new),
                }],
            )
            .map(|_| ())
        })
    }

    /// Make the whole text of `pos` a link to `href`, or with `None` plain text again, as one undo
    /// step. With `text` the cell says that; an empty one without it says its address. Refused on a
    /// number and a formula, where LibreOffice keeps none (`doc/ods-format.md` §3.10).
    pub fn set_link(
        &self,
        sheet: usize,
        pos: Pos,
        href: Option<&str>,
        text: Option<&str>,
    ) -> Result<()> {
        // A space in an address is written as `%20`, as LibreOffice writes it.
        let href = href.map(|href| href.trim().replace(' ', "%20"));
        if let Some(href) = &href
            && (href.is_empty() || href.chars().any(char::is_control))
        {
            return Err(Error::BadSheet(tr!("a link needs an address").to_owned()));
        }
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let was = s.get(pos);
            let formula = s.formula(pos).is_some();
            let mut actions = Vec::new();
            let says = match (text.filter(|text| !text.is_empty()), &was) {
                (Some(text), _) => text.to_owned(),
                (None, CellValue::Text(text)) if !formula => text.clone(),
                (None, CellValue::Empty) if !formula => href.clone().unwrap_or_default(),
                _ => {
                    return Err(Error::BadSheet(tr!(
                        "{cell} holds no text, and only text can be a link: give it one",
                        cell = crate::a1::format(None, pos)
                    )));
                }
            };
            let value = CellValue::Text(says.clone());
            if formula {
                actions.push(Action::SetFormula {
                    sheet,
                    pos,
                    formula: None,
                    value,
                });
            } else if !says.is_empty() && value != was {
                actions.push(Action::SetCell { sheet, pos, value });
            }
            let links: Vec<Hyperlink> = (href.into_iter())
                .map(|href| Hyperlink {
                    chars: 0..says.chars().count(),
                    href,
                })
                .collect();
            let links = Hyperlink::on(&says, &links);
            if s.links_at(pos) != links {
                actions.push(Action::SetLinks { sheet, pos, links });
            }
            if actions.is_empty() {
                return Ok(());
            }
            apply_batch(state, sheet, actions).map(|_| ())
        })
    }

    /// Every cell of a sheet with links in its text, and the links.
    pub fn links(&self, sheet: usize) -> Result<Vec<(Pos, Vec<Hyperlink>)>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.links()
            .map(|(pos, links)| (pos, links.to_vec()))
            .collect())
    }

    /// Every comment on a sheet, by the cell it is on.
    pub fn comments(&self, sheet: usize) -> Result<Vec<(Pos, Comment)>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.comments().map(|(pos, c)| (pos, c.clone())).collect())
    }

    /// A sheet's conditional-format rules, first-holding-wins order (`doc/conditional-format.md`).
    pub fn rules(&self, sheet: usize) -> Result<Vec<rule::Rule>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.rules().to_vec())
    }

    /// Replace a sheet's rules, the whole list, as one undo step. A condition that is not
    /// OpenFormula, or a rule with no range, is refused.
    pub fn set_rules(&self, sheet: usize, rules: Vec<rule::Rule>) -> Result<()> {
        for r in &rules {
            if r.ranges.is_empty() {
                return Err(Error::Formula(
                    tr!("a rule needs a range to apply to").to_owned(),
                ));
            }
            if let Err(e) = formula::parse::parse(&r.condition) {
                return Err(Error::Formula(tr!(
                    "\"{text}\" is not a formula: {why}",
                    text = r.condition,
                    why = e
                )));
            }
        }
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            if s.rules() == rules.as_slice() {
                return Ok(());
            }
            apply_batch(state, sheet, vec![Action::SetRules { sheet, rules }]).map(|_| ())
        })
    }

    /// Add a rule after every rule the sheet has — lowest priority. Returns its index.
    pub fn add_rule(&self, sheet: usize, rule: rule::Rule) -> Result<usize> {
        let mut rules = self.rules(sheet)?;
        rules.push(rule);
        let index = rules.len() - 1;
        self.set_rules(sheet, rules)?;
        Ok(index)
    }

    /// Take away the rule at `index`.
    pub fn remove_rule(&self, sheet: usize, index: usize) -> Result<rule::Rule> {
        let mut rules = self.rules(sheet)?;
        if index >= rules.len() {
            return Err(Error::BadSheet(tr!("no rule {number}", number = index + 1)));
        }
        let removed = rules.remove(index);
        self.set_rules(sheet, rules)?;
        Ok(removed)
    }

    /// A sheet's data bars ([`crate::DataBar`]); a cell in several has the first.
    pub fn bars(&self, sheet: usize) -> Result<Vec<DataBar>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.bars().to_vec())
    }

    /// Replace a sheet's data bars, the whole list, as one undo step. One that cannot be drawn is
    /// refused.
    pub fn set_bars(&self, sheet: usize, bars: Vec<DataBar>) -> Result<()> {
        if let Some(why) = bars.iter().find_map(DataBar::wrong) {
            return Err(Error::Formula(why));
        }
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            if s.bars() == bars.as_slice() {
                return Ok(());
            }
            apply_batch(state, sheet, vec![Action::SetBars { sheet, bars }]).map(|_| ())
        })
    }

    /// Take away the data bar at `index`.
    pub fn remove_bar(&self, sheet: usize, index: usize) -> Result<DataBar> {
        let mut bars = self.bars(sheet)?;
        if index >= bars.len() {
            return Err(Error::BadSheet(tr!(
                "no data bar {number}",
                number = index + 1
            )));
        }
        let removed = bars.remove(index);
        self.set_bars(sheet, bars)?;
        Ok(removed)
    }

    /// The day the document counts dates from, as days since 1970-01-01.
    pub fn null_date(&self) -> i64 {
        self.state.read().unwrap().doc.null_date
    }

    /// What a sheet's cells accept ([`crate::validation`]).
    pub fn validations(&self, sheet: usize) -> Result<Vec<Validation>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.validations().to_vec())
    }

    /// The rule for what is typed into one cell.
    pub fn validation_at(&self, sheet: usize, pos: Pos) -> Result<Option<Validation>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.validation_at(pos).cloned())
    }

    /// Say what some cells accept from now on, in place of what they did, as one undo step. What
    /// they hold stays, accepted or not. A formula that is not OpenFormula, a rule with no range
    /// and a list with nothing in it are refused.
    pub fn set_validation(&self, sheet: usize, rule: Validation) -> Result<()> {
        if rule.ranges.is_empty() {
            return Err(Error::Formula(
                tr!("a rule needs a range to apply to").to_owned(),
            ));
        }
        if rule.accepts == Accepts::OneOf(Vec::new()) {
            return Err(Error::Formula(tr!("a list needs an entry").to_owned()));
        }
        for formula in rule.accepts.formulas() {
            if let Err(e) = formula::parse::parse(formula) {
                return Err(Error::Formula(tr!(
                    "\"{text}\" is not a formula: {why}",
                    text = formula,
                    why = e
                )));
            }
        }
        self.change_validations(sheet, |held| validation::placed(held, rule))
    }

    /// Have a range accept anything again, as one undo step.
    pub fn clear_validation(&self, sheet: usize, start: Pos, end: Pos) -> Result<()> {
        self.change_validations(sheet, |held| validation::cleared(held, (start, end)))
    }

    fn change_validations(
        &self,
        sheet: usize,
        change: impl FnOnce(&[Validation]) -> Vec<Validation>,
    ) -> Result<()> {
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let validations = change(s.validations());
            if validation::same(s.validations(), &validations) {
                return Ok(());
            }
            let edit = Action::SetValidations { sheet, validations };
            apply_batch(state, sheet, vec![edit]).map(|_| ())
        })
    }

    /// Every checkbox on a sheet, by the cell it is drawn in.
    pub fn checkboxes(&self, sheet: usize) -> Result<Vec<(Pos, Checkbox)>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.checkboxes().map(|(pos, c)| (pos, c.clone())).collect())
    }

    /// Tick or untick the checkbox in `pos`, returning whether it is ticked now. A linked
    /// checkbox's state is its linked cell: `TRUE`/`FALSE`, or `1`/`0` where the cell holds a
    /// number as LibreOffice stores one, recalculated in the same undo step. An unlinked one flips
    /// its own state.
    pub fn toggle_checkbox(&self, sheet: usize, pos: Pos) -> Result<bool> {
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let checkbox = s
                .checkbox(pos)
                .cloned()
                .ok_or_else(|| Error::BadSheet(tr!("no checkbox in that cell").to_owned()))?;
            let now = !checkbox_state(&state.doc, sheet, &checkbox);
            let edit = match &checkbox.link {
                Some(link) => {
                    let target = match &link.sheet {
                        Some(name) => state
                            .doc
                            .sheets
                            .iter()
                            .position(|s| &s.name == name)
                            .ok_or_else(|| {
                                Error::BadSheet(tr!("no such sheet: {name}", name = name))
                            })?,
                        None => sheet,
                    };
                    // In the cell's own spelling: ticks kept as `1`/`0` stay numbers, so a sum
                    // over them still works.
                    let value = match state.doc.sheet(target).map(|s| s.get(link.pos)) {
                        Some(CellValue::Number(_)) => CellValue::Number(f64::from(u8::from(now))),
                        _ => CellValue::Bool(now),
                    };
                    Action::SetCell {
                        sheet: target,
                        pos: link.pos,
                        value,
                    }
                }
                None => Action::SetCheckbox {
                    sheet,
                    pos,
                    checkbox: Some(Box::new(Checkbox {
                        checked: now,
                        ..checkbox
                    })),
                },
            };
            commit(state, sheet, vec![edit], RecalcMode::Document)?;
            Ok(now)
        })
    }

    /// A sheet's autofilter, if it has one.
    pub fn filter(&self, sheet: usize) -> Result<Option<Filter>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.filter().cloned())
    }

    /// The list one field of a sheet's filter opens, or `None` without a filter.
    pub fn filter_list(&self, sheet: usize, field: u32) -> Result<Option<Picker>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok((s.filter()).map(|filter| Picker::open(&state.doc, sheet, filter, field)))
    }

    /// The rows the filter hides, in order; empty without a filter.
    pub fn hidden_rows(&self, sheet: usize) -> Result<Vec<u32>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.hidden_rows(state.doc.null_date, state.doc.locale.as_ref()))
    }

    /// Format a rectangle as a table: an autofilter, alternating row shading, an optional totals
    /// row and a named range, as one undo step; returns the name. ODF has no table object, so
    /// these are ordinary edits (`table_format`) and undoing them is clearing each. Bounded by
    /// [`MAX_EDITED_CELLS`](crate::MAX_EDITED_CELLS).
    pub fn format_table(
        &self,
        sheet: usize,
        start: Pos,
        end: Pos,
        options: table_format::TableOptions,
    ) -> Result<String> {
        let _ = Self::rectangle(start, end)?;
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let plan = table_format::plan(sheet, start, end, &options, s, &state.doc.names)?;
            let inverse = state
                .doc
                .apply(Action::Batch(plan.actions))
                .ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(plan.name)
        })
    }

    /// Whether `sheet`'s first row reads as headings: a filter whose header sits in row 1, or a
    /// row of plain text over a contiguous table holding something besides text (not a lone title
    /// above a wider row of headings).
    #[must_use]
    pub fn first_row_is_header(&self, sheet: usize) -> bool {
        let state = self.state.read().unwrap();
        let Some(s) = state.doc.sheet(sheet) else {
            return false;
        };
        sheet_first_row_is_header(s)
    }

    /// The nearest text in `pos`'s column that starts with `prefix`, for in-cell completion.
    /// Prefer a match above the active row, as it is the entry most recently used in that column;
    /// otherwise use the nearest match below. The active cell and formula results are not offers.
    #[must_use]
    pub fn text_completion(&self, sheet: usize, pos: Pos, prefix: &str) -> Option<String> {
        if prefix.is_empty() {
            return None;
        }
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet)?;
        let prefix = prefix.to_lowercase();
        s.text_cells_in_column(pos.col)
            .into_iter()
            .filter(|(at, value)| {
                at.row != pos.row
                    && value.to_lowercase().starts_with(&prefix)
                    && value.chars().count() > prefix.chars().count()
            })
            .min_by_key(|(at, _)| {
                // Entries above take precedence over entries below, then the closest row wins.
                (at.row >= pos.row, pos.row.abs_diff(at.row))
            })
            .map(|(_, value)| value)
    }
}

/// A referenced text cell that participated in a formula error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorCause {
    /// The sheet holding the cell.
    pub sheet: usize,
    /// The referenced cell.
    pub pos: Pos,
    /// What its value says about the failed formula, for example `is text: "n/a"`.
    pub reason: String,
}

fn sheet_first_row_is_header(s: &Sheet) -> bool {
    if s.used_rows() < 2 {
        return false;
    }
    if s.filter()
        .is_some_and(|f| f.start.row == 0 && f.contains_header)
    {
        return true;
    }
    let Some(first_col) = (0..s.used_cols()).find(|&col| !s.get(Pos::new(0, col)).is_empty())
    else {
        return false;
    };
    let (start, end) = chart::region(s, Pos::new(0, first_col));
    if start.row != 0 || !sort::has_header(s, start, end) {
        return false;
    }
    // A single cell in row 1 above a wider row of text headings is a title, not the headings.
    let text = |pos: Pos| matches!(s.get(pos), CellValue::Text(_)) && s.formula(pos).is_none();
    let row0_filled = (start.col..=end.col)
        .filter(|&col| !s.get(Pos::new(0, col)).is_empty())
        .count();
    let row1_text = (start.col..=end.col)
        .filter(|&col| text(Pos::new(1, col)))
        .count();
    !(row0_filled == 1 && row1_text > 1)
}
