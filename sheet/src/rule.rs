// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Conditional formatting's one rule type (`doc/conditional-format.md`, normative): while a
//! formula is true at a cell, a [`CellStyle`] is drawn over the cell's own. A [`Rule`] is an
//! OpenFormula condition, the ranges it covers, the cell its relative references are written from,
//! and the style. A sheet keeps them in order, and the first that holds at a cell is drawn
//! (`doc/ods-format.md` §3.6, measured).
//!
//! Whether a rule holds is derived as the sheet is drawn ([`applied`]), never stored. On file it
//! is ODF's `style:map` with `is-true-formula(…)` and `style:base-cell-address` on every cell
//! style in the range, applying a named style from `office:styles`, and LibreOffice's `calcext:`
//! copy beside it where the file has one (`crate::odf::conditional`).

use grind_core::tr;
use grind_core::tr_later;
use serde::{Deserialize, Serialize};

use crate::formula::eval::{Address, Engine};
use crate::formula::parse::{Expr, parse};
use crate::formula::shift::shift;
use crate::model::{Document, Pos};
use crate::style::CellStyle;

/// One rule: while `condition` holds at a cell of `ranges`, `style` is drawn over the cell's own.
/// Several ranges and one base, the shape both Excel's `sqref` and ODF's `style:base-cell-address`
/// give a rule; `condition` is written from `base` and moved to each cell like a fill ([`shift`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// The cells it applies to, each range top-left and bottom-right inclusive.
    pub ranges: Vec<(Pos, Pos)>,
    /// The cell `condition` is written from — its relative references are relative to this.
    pub base: Pos,
    /// OpenFormula in ODF syntax, with no `of:=` intro: `[.$E5]=TRUE()`.
    pub condition: String,
    /// What it draws. Only what this sets is drawn over the cell ([`CellStyle::over`]).
    pub style: CellStyle,
}

impl Rule {
    /// A rule over one range, written from its top-left cell.
    pub fn over(start: Pos, end: Pos, condition: impl Into<String>, style: CellStyle) -> Self {
        Rule {
            ranges: vec![(start, end)],
            base: start,
            condition: condition.into(),
            style,
        }
    }

    /// Whether `other` is the same rule, wherever each applies.
    pub(crate) fn says(&self, other: &Rule) -> bool {
        (&self.condition, self.base, &self.style) == (&other.condition, other.base, &other.style)
    }

    /// Whether `pos` is in one of its ranges.
    #[must_use]
    pub fn covers(&self, pos: Pos) -> bool {
        self.ranges
            .iter()
            .any(|(start, end)| within(pos, *start, *end))
    }

    /// Whether any of its ranges shares a cell with `start:end`.
    #[must_use]
    pub fn touches(&self, start: Pos, end: Pos) -> bool {
        self.ranges.iter().any(|(a, b)| {
            a.row <= end.row && start.row <= b.row && a.col <= end.col && start.col <= b.col
        })
    }

    /// The condition as it reads at `pos`: parsed, with relative references moved from
    /// [`Rule::base`]. `None` when it does not parse, and then it never holds.
    #[must_use]
    pub(crate) fn condition_at(&self, pos: Pos) -> Option<Expr> {
        let expr = parse(&self.condition).ok()?;
        let rows = i64::from(pos.row) - i64::from(self.base.row);
        let cols = i64::from(pos.col) - i64::from(self.base.col);
        Some(shift(&expr, rows, cols))
    }

    /// Whether the condition holds at `pos` of `sheet`. A non-logical value is converted as §6.3.6
    /// says; an error, or a condition that will not parse, is false.
    pub fn holds(&self, engine: &mut Engine, sheet: usize, pos: Pos) -> bool {
        let Some(expr) = self.condition_at(pos) else {
            return false;
        };
        let at = Address::new(sheet, pos);
        engine.value_of(&expr, at).to_logical().unwrap_or(false)
    }
}

pub(crate) fn within(pos: Pos, start: Pos, end: Pos) -> bool {
    (start.row..=end.row).contains(&pos.row) && (start.col..=end.col).contains(&pos.col)
}

/// The style the first rule holding at `pos` draws, if any. `engine` is the caller's so a
/// screenful shares one cache; it should be `Engine::over_cached`, since a rule is about what
/// the sheet shows.
pub fn applied<'d>(
    doc: &'d Document,
    engine: &mut Engine,
    sheet: usize,
    pos: Pos,
) -> Option<&'d CellStyle> {
    doc.sheet(sheet)?
        .rules()
        .iter()
        .filter(|rule| rule.covers(pos))
        .find(|rule| rule.holds(engine, sheet, pos))
        .map(|rule| &rule.style)
}

/// A rule's condition as written on a `style:map`: `is-true-formula(…)` (`doc/ods-format.md`
/// §3.6).
#[must_use]
pub(crate) fn odf_condition(condition: &str) -> String {
    format!("is-true-formula({})", strip_intro(condition))
}

/// The same as LibreOffice's `calcext:condition` spells it: `formula-is(…)`.
#[must_use]
pub(crate) fn calcext_condition(condition: &str) -> String {
    format!("formula-is({})", strip_intro(condition))
}

fn strip_intro(condition: &str) -> &str {
    let c = condition.trim();
    let c = c.trim_prefix("of:");
    c.trim_prefix('=')
}

/// A `style:condition` read off a `style:map`, as the model's condition written from `base`.
/// `is-true-formula(…)` is the rule itself; value comparisons (`cell-content()>5`,
/// `cell-content-is-between(1,5)`) are read as formulas about the cell, relative to `base`
/// (`doc/conditional-format.md` §1). Anything else is `None`, and the file's map is kept where a
/// save does not touch it.
#[must_use]
pub(crate) fn from_odf_condition(condition: &str, base: Pos) -> Option<String> {
    let condition = condition.trim();
    if let Some(inner) = call(condition, "is-true-formula") {
        let inner = strip_intro(inner);
        parse(inner).ok()?;
        return Some(inner.to_owned());
    }
    let me = format!("[.{}]", crate::a1::format(None, base));
    for (name, negated) in [
        ("cell-content-is-between", false),
        ("cell-content-is-not-between", true),
    ] {
        if let Some(inner) = call(condition, name) {
            let (low, high) = split_pair(inner)?;
            parse(low).ok()?;
            parse(high).ok()?;
            return Some(if negated {
                format!("OR({me}<{low};{me}>{high})")
            } else {
                format!("AND({me}>={low};{me}<={high})")
            });
        }
    }
    let rest = condition.strip_prefix("cell-content()")?.trim_start();
    // Longest operator first, so `<=` is not read as `<` and `=…`.
    let op = ["<=", ">=", "!=", "<", ">", "="]
        .into_iter()
        .find(|op| rest.starts_with(op))?;
    let value = rest[op.len()..].trim();
    parse(value).ok()?;
    let op = if op == "!=" { "<>" } else { op };
    Some(format!("{me}{op}{value}"))
}

/// An order of `n` rules honouring every `(a, b)` in `before` (`a` first), otherwise their
/// numbering. A file states the maps' order per cell style, a partial order; a cycle is broken by
/// numbering.
#[must_use]
pub fn priority(n: usize, before: &[(usize, usize)]) -> Vec<usize> {
    let mut pending: Vec<usize> = vec![0; n];
    for (_, b) in before {
        pending[*b] += 1;
    }
    let mut done = vec![false; n];
    let mut order = Vec::with_capacity(n);
    while order.len() < n {
        let next = (0..n)
            .find(|i| !done[*i] && pending[*i] == 0)
            .or_else(|| (0..n).find(|i| !done[*i]))
            .expect("fewer than n placed");
        done[next] = true;
        order.push(next);
        for (a, b) in before {
            if *a == next {
                pending[*b] -= 1;
            }
        }
    }
    order
}

/// `rule` after all of `rules`, as one with an earlier piece of itself where no cell gets another
/// first rule by that: LibreOffice cuts a rule in two where another one shares only some of its
/// cells (`doc/ods-format.md` §3.6).
pub(crate) fn join(rules: &mut Vec<Rule>, mut rule: Rule) {
    if let Some(at) = rules.iter().rposition(|other| other.says(&rule)) {
        let clear = |ranges: &[(Pos, Pos)]| {
            let between = &rules[at + 1..];
            !(ranges.iter()).any(|(start, end)| between.iter().any(|r| r.touches(*start, *end)))
        };
        if clear(&rule.ranges) {
            let earlier = &mut rules[at].ranges;
            earlier.append(&mut rule.ranges);
            *earlier = rectangles(std::mem::take(earlier));
            return;
        }
        if clear(&rules[at].ranges) {
            let mut ranges = rules.remove(at).ranges;
            ranges.append(&mut rule.ranges);
            rule.ranges = rectangles(ranges);
        }
    }
    rules.push(rule);
}

/// Rectangles of cells joined where they can be — side by side on the same rows, then stacked on
/// the same columns — so one run per row in a file comes back as the range somebody chose.
#[must_use]
pub fn rectangles(mut rects: Vec<(Pos, Pos)>) -> Vec<(Pos, Pos)> {
    let join = |rects: &mut Vec<(Pos, Pos)>, beside: fn(&(Pos, Pos), &(Pos, Pos)) -> bool| {
        let mut out: Vec<(Pos, Pos)> = Vec::with_capacity(rects.len());
        for rect in rects.drain(..) {
            match out.iter_mut().find(|r| beside(r, &rect)) {
                Some(r) => {
                    r.1 = Pos::new(r.1.row.max(rect.1.row), r.1.col.max(rect.1.col));
                    r.0 = Pos::new(r.0.row.min(rect.0.row), r.0.col.min(rect.0.col));
                }
                None => out.push(rect),
            }
        }
        *rects = out;
    };
    // Same rows, touching columns.
    join(&mut rects, |a, b| {
        a.0.row == b.0.row
            && a.1.row == b.1.row
            && (b.0.col <= a.1.col.saturating_add(1) && a.0.col <= b.1.col.saturating_add(1))
    });
    // Repeated until nothing joins, since a join can make a rectangle touch one already passed.
    loop {
        let before = rects.len();
        join(&mut rects, |a, b| {
            a.0.col == b.0.col
                && a.1.col == b.1.col
                && (b.0.row <= a.1.row.saturating_add(1) && a.0.row <= b.1.row.saturating_add(1))
        });
        if rects.len() == before {
            break;
        }
    }
    rects
}

// ---------------------------------------------------------------------------------------------
// Editing a rule from a window: what "light red fill" writes, how `=B2>0` becomes ODF, and how a
// rule reads in a list, so every shell's dialog agrees (`doc/conditional-format.md` §4). The CLI's
// flags can say more; either reads the other's rules.
// ---------------------------------------------------------------------------------------------

/// What a rule draws, as a window offers it: one choice from a short list. Each fill carries a
/// text colour that reads on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    RedFill,
    YellowFill,
    GreenFill,
    BlueFill,
    RedText,
    GreenText,
    Bold,
    Strike,
}

impl Look {
    pub const ALL: [Look; 8] = [
        Look::RedFill,
        Look::YellowFill,
        Look::GreenFill,
        Look::BlueFill,
        Look::RedText,
        Look::GreenText,
        Look::Bold,
        Look::Strike,
    ];

    /// What a picker calls it, in sentence case.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Look::RedFill => tr_later!("Light red fill"),
            Look::YellowFill => tr_later!("Yellow fill"),
            Look::GreenFill => tr_later!("Green fill"),
            Look::BlueFill => tr_later!("Blue fill"),
            Look::RedText => tr_later!("Red text"),
            Look::GreenText => tr_later!("Green text"),
            Look::Bold => tr_later!("Bold"),
            Look::Strike => tr_later!("Strikethrough"),
        }
    }

    /// One word for it, for a shell whose verbs are typed: `:rule red =B2>0`.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Look::RedFill => "red",
            Look::YellowFill => "yellow",
            Look::GreenFill => "green",
            Look::BlueFill => "blue",
            Look::RedText => "red-text",
            Look::GreenText => "green-text",
            Look::Bold => "bold",
            Look::Strike => "strike",
        }
    }

    /// The look a [`Look::word`] names, case-insensitively.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Look> {
        Look::ALL
            .into_iter()
            .find(|look| look.word().eq_ignore_ascii_case(word.trim()))
    }

    /// The style it draws over a cell.
    #[must_use]
    pub fn style(self) -> CellStyle {
        let fill = |background: &str, color: &str| CellStyle {
            background: Some(background.to_owned()),
            color: Some(color.to_owned()),
            ..CellStyle::default()
        };
        let ink = |color: &str| CellStyle {
            color: Some(color.to_owned()),
            ..CellStyle::default()
        };
        match self {
            Look::RedFill => fill("#ffc7ce", "#9c0006"),
            Look::YellowFill => fill("#ffeb9c", "#9c5700"),
            Look::GreenFill => fill("#c6efce", "#006100"),
            Look::BlueFill => fill("#bdd7ee", "#1f3864"),
            Look::RedText => ink("#c00000"),
            Look::GreenText => ink("#007a33"),
            Look::Bold => CellStyle {
                font_weight: Some("bold".to_owned()),
                ..CellStyle::default()
            },
            Look::Strike => CellStyle {
                line_through: Some("solid".to_owned()),
                ..CellStyle::default()
            },
        }
    }

    /// Which look `style` is, when it is exactly one of them.
    #[must_use]
    pub fn of(style: &CellStyle) -> Option<Look> {
        Look::ALL.into_iter().find(|look| look.style() == *style)
    }
}

/// A condition as somebody typed it — display syntax, `=B2>0` or `B2>0`, written from the range's
/// top-left cell — as the ODF a [`Rule`] stores (`[.B2]>0`), through
/// [`crate::formula::display::from_display`], with the same errors a cell's formula gets.
pub(crate) fn condition_from_display(
    text: &str,
) -> Result<String, crate::formula::display::DisplayError> {
    let text = text.trim();
    let body = text.trim_prefix('=');
    let odf = crate::formula::display::from_display(&format!("={body}"))?;
    Ok(odf.trim_prefix('=').to_owned())
}

/// A rule's condition as a window shows it, display syntax with its `=`; one that will not parse
/// is shown as stored.
#[must_use]
pub fn condition_to_display(rule: &Rule) -> String {
    crate::formula::display::to_display(strip_intro(&rule.condition))
        .unwrap_or_else(|_| rule.condition.clone())
}

/// A rule's ranges as A1 text: `B2:B9 D2`.
#[must_use]
pub fn ranges_text(rule: &Rule) -> String {
    rule.ranges
        .iter()
        .map(|&(a, b)| range_hint(a, b))
        .collect::<Vec<_>>()
        .join(" ")
}

/// What a rule draws, in words: a [`Look`]'s label, or the properties it sets.
#[must_use]
pub fn look_text(style: &CellStyle) -> String {
    if let Some(look) = Look::of(style) {
        return grind_core::said(look.label()).to_owned();
    }
    let mut out = Vec::new();
    if style.font_weight.as_deref() == Some("bold") {
        out.push(tr!("bold").to_owned());
    }
    if style.font_style.as_deref() == Some("italic") {
        out.push(tr!("italic").to_owned());
    }
    if style.is_underlined() {
        out.push(tr!("underlined").to_owned());
    }
    if style.is_struck() {
        out.push(tr!("strikethrough").to_owned());
    }
    if let Some(color) = &style.color {
        out.push(tr!("text {color}", color = color));
    }
    if let Some(background) = &style.background {
        out.push(tr!("fill {color}", color = background));
    }
    if let Some(size) = &style.font_size {
        out.push(size.clone());
    }
    if out.is_empty() {
        tr!("other formatting").to_owned()
    } else {
        out.join(", ")
    }
}

/// One rule as one tab-separated line: `B2:B9   =B2>0   Light red fill`.
#[must_use]
pub fn summary(rule: &Rule) -> String {
    format!(
        "{}\t{}\t{}",
        ranges_text(rule),
        condition_to_display(rule),
        look_text(&rule.style)
    )
}

/// A rule from a dialog's fields, added after the sheet's others: `ranges` as A1 text (several
/// split by spaces, commas or semicolons; on `sheet` unless one names its own), a condition in
/// display syntax from the first range's top-left cell, and a look. Returns the sheet and the
/// rule's index; the `Err` is a sentence a dialog can show.
pub fn add_from_input(
    app: &crate::App,
    sheet: usize,
    ranges: &str,
    condition: &str,
    look: Look,
) -> Result<(usize, usize), String> {
    let mut on = None;
    let mut rects = Vec::new();
    for piece in ranges
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|p| !p.is_empty())
    {
        let reference = crate::a1::parse(piece).map_err(|e| format!("{piece}: {e}"))?;
        let (s, start, end) =
            crate::a1::resolve_in(app, sheet, &reference).map_err(|e| format!("{piece}: {e}"))?;
        if on.is_some_and(|first| first != s) {
            return Err(tr!("A rule's ranges must all be on one sheet").to_owned());
        }
        on = Some(s);
        rects.push((start, end));
    }
    let (Some(on), Some(&(base, _))) = (on, rects.first()) else {
        return Err(tr!("A rule needs a range to apply to").to_owned());
    };
    if condition.trim().trim_start_matches('=').trim().is_empty() {
        return Err(
            tr!("A rule needs a condition: a formula that is true where it applies").to_owned(),
        );
    }
    let condition = condition_from_display(condition)
        .map_err(|e| tr!("The condition is not a formula: {why}", why = e.message))?;
    let rule = Rule {
        ranges: rects,
        base,
        condition,
        style: look.style(),
    };
    app.add_rule(on, rule)
        .map(|index| (on, index))
        .map_err(|e| e.to_string())
}

/// What a new rule's condition field starts with: the selection's top-left cell, so only the
/// comparison is left to type.
#[must_use]
pub fn condition_hint(start: Pos) -> String {
    format!("={}>", crate::a1::format(None, start))
}

/// What a new rule's range field starts with: the selection.
#[must_use]
pub fn range_hint(start: Pos, end: Pos) -> String {
    if start == end {
        crate::a1::format(None, start)
    } else {
        format!(
            "{}:{}",
            crate::a1::format(None, start),
            crate::a1::format(None, end)
        )
    }
}

/// The argument text of `name(…)`, when `text` is exactly one call of it.
pub(crate) fn call<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    text.strip_prefix(name)?
        .trim_start()
        .strip_prefix('(')?
        .strip_suffix(')')
}

/// `a,b` split at its one top-level comma — outside quotes and brackets.
pub(crate) fn split_pair(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut quoted = false;
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' | '[' | '{' if !quoted => depth += 1,
            ')' | ']' | '}' if !quoted => depth -= 1,
            ',' if !quoted && depth == 0 => {
                return Some((text[..i].trim(), text[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CellValue, Sheet};

    fn green() -> CellStyle {
        CellStyle {
            background: Some("#97e8ca".into()),
            ..CellStyle::default()
        }
    }

    #[test]
    fn a_relative_reference_moves_from_the_base_and_an_absolute_one_does_not() {
        let rule = Rule::over(Pos::new(4, 1), Pos::new(6, 3), "[.$E5]=TRUE()", green());
        let at = rule.condition_at(Pos::new(6, 3)).unwrap();
        assert_eq!(at.to_string(), "[.$E7]=TRUE()");
        assert!(rule.covers(Pos::new(5, 2)));
        assert!(!rule.covers(Pos::new(7, 2)));
    }

    #[test]
    fn the_first_rule_that_holds_is_the_one_drawn() {
        let mut doc = Document::default();
        let mut sheet = Sheet::new("Sheet1");
        sheet.set(Pos::new(0, 0), CellValue::Number(5.0));
        let red = CellStyle {
            background: Some("#ff0000".into()),
            ..CellStyle::default()
        };
        sheet.set_rules(vec![
            Rule::over(Pos::new(0, 0), Pos::new(0, 0), "[.A1]>0", red.clone()),
            Rule::over(Pos::new(0, 0), Pos::new(0, 0), "[.A1]>1", green()),
        ]);
        doc.sheets = vec![sheet];
        let mut engine = Engine::over_cached(&doc);
        assert_eq!(applied(&doc, &mut engine, 0, Pos::new(0, 0)), Some(&red));
        assert_eq!(applied(&doc, &mut engine, 0, Pos::new(1, 0)), None);
    }

    #[test]
    fn a_rule_touches_what_shares_a_cell_with_it() {
        let pos = |row, col| Pos::new(row, col);
        let rule = Rule::over(pos(2, 3), pos(4, 6), "1", green());
        for (start, end, touches) in [
            (pos(4, 6), pos(9, 9), true),
            (pos(0, 0), pos(2, 3), true),
            (pos(3, 4), pos(3, 4), true),
            (pos(0, 0), pos(9, 9), true),
            (pos(5, 3), pos(9, 6), false),
            (pos(0, 3), pos(1, 6), false),
            (pos(2, 7), pos(4, 9), false),
            (pos(2, 0), pos(4, 2), false),
        ] {
            assert_eq!(rule.touches(start, end), touches, "{start:?} to {end:?}");
        }
    }

    #[test]
    fn an_order_honours_what_must_come_before() {
        assert_eq!(priority(3, &[]), [0, 1, 2]);
        assert_eq!(priority(3, &[(2, 0), (2, 0), (1, 0)]), [1, 2, 0]);
        assert_eq!(priority(4, &[(2, 1), (1, 3)]), [0, 2, 1, 3]);
        // A circle is broken by numbering, after what is outside it.
        assert_eq!(priority(4, &[(1, 2), (2, 1), (3, 1)]), [0, 3, 1, 2]);
    }

    #[test]
    fn a_rule_in_pieces_is_one_unless_that_changes_which_rule_is_first() {
        let rule = |condition: &str, rows: (u32, u32)| Rule {
            base: Pos::new(0, 0),
            ..Rule::over(
                Pos::new(rows.0, 0),
                Pos::new(rows.1, 0),
                condition,
                CellStyle::default(),
            )
        };
        let (a, b) = ("[.A1]>1", "[.A1]>2");
        for (pieces, joined) in [
            // Into the earlier one, and into the later one past a rule on its own cells only.
            (
                vec![rule(a, (0, 0)), rule(b, (0, 0)), rule(b, (1, 5))],
                vec![rule(a, (0, 0)), rule(b, (0, 5))],
            ),
            (
                vec![rule(b, (1, 5)), rule(a, (0, 0)), rule(b, (0, 0))],
                vec![rule(a, (0, 0)), rule(b, (0, 5))],
            ),
            // `b` is second on row 1 and first on row 2, which one rule cannot say.
            (
                vec![rule(b, (2, 2)), rule(a, (1, 2)), rule(b, (1, 1))],
                vec![rule(b, (2, 2)), rule(a, (1, 2)), rule(b, (1, 1))],
            ),
        ] {
            let mut rules = Vec::new();
            for piece in pieces {
                join(&mut rules, piece);
            }
            assert_eq!(rules, joined);
        }
    }

    #[test]
    fn rectangles_join_beside_and_below() {
        let rect = |t, l, b, r| (Pos::new(t, l), Pos::new(b, r));
        for (cells, joined) in [
            // Beside, in either order, overlapping or touching.
            (
                vec![rect(0, 0, 1, 1), rect(0, 2, 1, 3)],
                vec![rect(0, 0, 1, 3)],
            ),
            (
                vec![rect(0, 2, 1, 3), rect(0, 0, 1, 1)],
                vec![rect(0, 0, 1, 3)],
            ),
            (
                vec![rect(0, 0, 1, 5), rect(0, 2, 1, 3)],
                vec![rect(0, 0, 1, 5)],
            ),
            // Below.
            (
                vec![rect(0, 0, 0, 3), rect(1, 0, 1, 3)],
                vec![rect(0, 0, 1, 3)],
            ),
            (
                vec![rect(1, 0, 1, 3), rect(0, 0, 0, 3)],
                vec![rect(0, 0, 1, 3)],
            ),
            // The middle one last joins all three.
            (
                vec![rect(0, 0, 0, 0), rect(2, 0, 2, 0), rect(1, 0, 1, 0)],
                vec![rect(0, 0, 2, 0)],
            ),
        ] {
            assert_eq!(rectangles(cells.clone()), joined, "{cells:?}");
        }
        for apart in [
            // A gap between, on one side and the other.
            vec![rect(0, 0, 1, 1), rect(0, 3, 1, 4)],
            vec![rect(0, 3, 1, 4), rect(0, 0, 1, 1)],
            vec![rect(0, 0, 0, 1), rect(2, 0, 2, 1)],
            vec![rect(2, 0, 2, 1), rect(0, 0, 0, 1)],
            // One edge alike and not the other.
            vec![rect(0, 0, 1, 1), rect(0, 2, 2, 3)],
            vec![rect(0, 0, 0, 1), rect(1, 0, 1, 2)],
        ] {
            assert_eq!(rectangles(apart.clone()), apart);
        }
    }

    #[test]
    fn a_pair_is_split_at_its_own_comma() {
        for (pair, halves) in [
            ("1, 2", Some(("1", "2"))),
            (r#""a,b",2"#, Some((r#""a,b""#, "2"))),
            (r#""(",2"#, Some((r#""(""#, "2"))),
            (r#""a)",(2)"#, Some((r#""a)""#, "(2)"))),
            ("MIN(1,2),[.A1]", Some(("MIN(1,2)", "[.A1]"))),
            ("{1,2},MAX((3),4)", Some(("{1,2}", "MAX((3),4)"))),
            ("MIN(1,2)", None),
            ("1", None),
        ] {
            assert_eq!(split_pair(pair), halves, "{pair}");
        }
    }

    #[test]
    fn what_a_window_starts_with_and_says() {
        assert_eq!(condition_hint(Pos::new(1, 1)), "=B2>");
        for look in Look::ALL {
            assert_eq!(Look::of(&look.style()), Some(look));
            assert_eq!(look_text(&look.style()), look.label());
            let fills = look.label().ends_with("fill");
            assert_eq!(look.style().background.is_some(), fills);
            let inked = fills || look.label().ends_with("text");
            assert_eq!(look.style().color.is_some(), inked);
        }
    }

    #[test]
    fn an_error_or_a_condition_that_does_not_parse_draws_nothing() {
        let mut doc = Document::default();
        let mut sheet = Sheet::new("Sheet1");
        sheet.set_rules(vec![
            Rule::over(Pos::new(0, 0), Pos::new(0, 0), "1/0", green()),
            Rule::over(Pos::new(0, 0), Pos::new(0, 0), "((", green()),
        ]);
        doc.sheets = vec![sheet];
        let mut engine = Engine::over_cached(&doc);
        assert_eq!(applied(&doc, &mut engine, 0, Pos::new(0, 0)), None);
    }

    #[test]
    fn the_value_comparisons_are_read_as_formulas_about_the_cell() {
        let b2 = Pos::new(1, 1);
        assert_eq!(
            from_odf_condition("is-true-formula([.$A2]>0)", b2).as_deref(),
            Some("[.$A2]>0")
        );
        assert_eq!(
            from_odf_condition("cell-content()>=5", b2).as_deref(),
            Some("[.B2]>=5")
        );
        assert_eq!(
            from_odf_condition("cell-content()!=\"x\"", b2).as_deref(),
            Some("[.B2]<>\"x\"")
        );
        assert_eq!(
            from_odf_condition("cell-content-is-between(1,[.$C$1])", b2).as_deref(),
            Some("AND([.B2]>=1;[.B2]<=[.$C$1])")
        );
        assert_eq!(
            from_odf_condition("cell-content-is-not-between(1,5)", b2).as_deref(),
            Some("OR([.B2]<1;[.B2]>5)")
        );
        assert_eq!(
            from_odf_condition("cell-content-is-whole-number()", b2),
            None
        );
        assert_eq!(odf_condition("of:=[.A1]>0"), "is-true-formula([.A1]>0)");
    }

    #[test]
    fn a_condition_typed_in_display_syntax_is_stored_in_odf_and_shown_back() {
        assert_eq!(
            condition_from_display("=B2>0").unwrap(),
            condition_from_display(" B2>0").unwrap()
        );
        let odf = condition_from_display("=AND($E5; b2<>\"x\")").unwrap();
        assert_eq!(odf, "AND([.$E5];[.B2]<>\"x\")");
        assert!(condition_from_display("=B2>").is_err());
        let rule = Rule::over(Pos::new(1, 1), Pos::new(8, 1), odf, Look::RedFill.style());
        assert_eq!(condition_to_display(&rule), "=AND($E5;B2<>\"x\")");
        assert_eq!(summary(&rule), "B2:B9\t=AND($E5;B2<>\"x\")\tLight red fill");
    }

    #[test]
    fn a_rule_is_added_from_a_dialogs_fields_or_refused_in_a_sentence() {
        let app = crate::App::new();
        assert_eq!(
            add_from_input(&app, 0, "B2:B9, D2", "=B2>0", Look::GreenFill),
            Ok((0, 0))
        );
        let rules = app.rules(0).unwrap();
        assert_eq!(ranges_text(&rules[0]), "B2:B9 D2");
        assert_eq!(rules[0].base, Pos::new(1, 1));
        assert_eq!(rules[0].condition, "[.B2]>0");
        assert_eq!(Look::of(&rules[0].style), Some(Look::GreenFill));
        assert!(add_from_input(&app, 0, "", "=B2>0", Look::Bold).is_err());
        assert!(add_from_input(&app, 0, "B2", "=", Look::Bold).is_err());
        assert!(
            add_from_input(&app, 0, "B2", &condition_hint(Pos::new(1, 1)), Look::Bold).is_err()
        );
        assert!(add_from_input(&app, 0, "B2:", "=B2>0", Look::Bold).is_err());
        assert_eq!(app.rules(0).unwrap().len(), 1);
    }

    #[test]
    fn every_look_draws_something_and_is_recognised_as_itself() {
        for look in Look::ALL {
            assert!(!look.style().is_plain(), "{look:?}");
            assert_eq!(Look::of(&look.style()), Some(look));
            assert_eq!(Look::from_word(&look.word().to_uppercase()), Some(look));
        }
        assert_eq!(look_text(&green()), "fill #97e8ca");
    }
}
