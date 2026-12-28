// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where a selection is, as a name box, a status bar and a screen reader say it, and where a typed
//! place points — the name box's other half. Everything resolves through [`crate::a1`].

mod explore;

pub use explore::{Part, Scene};

use crate::nav::Selection;
use crate::view::Overlays;
use crate::{App, Pos, Viewports, a1, summary};
use grind_core::tr;

/// What the name box shows for a selection: what it is called, or where its active cell is.
pub fn name_box(app: &App, sheet: usize, selection: Selection) -> String {
    name_of(app, sheet, selection).unwrap_or_else(|| a1::format(None, selection.active))
}

/// What the status bar says about a selection: nothing for one cell (the name box says where it
/// is), otherwise what it adds up to, `B2:C4 · Sum 21215.51 · Count 6 · Average
/// 3535.9`.
pub fn status(app: &App, sheet: usize, selection: Selection) -> String {
    if selection.is_single() {
        return String::new();
    }
    let (start, end) = selection.rect();
    summary::status_text(app, sheet, start, end)
}

/// What made the error in a lone selected cell, and where that is (`verbs::error_status`): a
/// status bar says the first and goes to the second when pressed.
pub fn error_cause(app: &App, sheet: usize, selection: Selection) -> Option<(String, usize, Pos)> {
    if !selection.is_single() {
        return None;
    }
    crate::verbs::error_status(app, sheet, selection.active)
}

/// What the comment on a lone selected cell says, where its first link goes (`Comment::line`,
/// `Hyperlink::line`) and what its rule tells whoever is about to type, as a line.
pub fn note(app: &App, sheet: usize, selection: Selection) -> Option<String> {
    if !selection.is_single() {
        return None;
    }
    let (at, _) = selection.rect();
    let cell = app.get_viewport(sheet, at.row..at.row + 1, at.col..at.col + 1);
    let cell = cell.ok()?;
    let comment = cell.comment(at.row, at.col).map(crate::Comment::line);
    let link = cell.links(at.row, at.col).first();
    let said: Vec<String> = (comment.into_iter())
        .chain(link.map(crate::Hyperlink::line))
        .chain(help(app, sheet, at))
        .collect();
    (!said.is_empty()).then(|| said.join("  \u{00b7}  "))
}

/// What the rule of the cell at `at` says while it is selected ([`crate::validation`]).
#[must_use]
pub fn help(app: &App, sheet: usize, at: Pos) -> Option<String> {
    let help = app.validation_at(sheet, at).ok()??.help?;
    let said = [help.title.as_str(), &help.text]
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "));
    let said: Vec<_> = said.into_iter().filter(|text| !text.is_empty()).collect();
    (help.shown && !said.is_empty()).then(|| said.join(": "))
}

/// Where a link goes, for the shell that was asked to follow it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goes {
    /// To cells of this document.
    Here(usize, Selection),
    /// To the web or a mail address: the platform's to open.
    Out(String),
}

/// Where the first link of a cell's text goes: `None` without one, and an error to say when it goes
/// nowhere grind takes it. Only a web and a mail address leave the document
/// (`grind_core::is_web_or_mail`); any other could start a program.
///
/// ponytail: a cell with several links follows its first; the one under the pointer needs the
/// text's layout, which is the shell's.
pub fn follow(app: &App, sheet: usize, pos: Pos) -> Option<Result<Goes, String>> {
    let cell = app.get_viewport(sheet, pos.row..pos.row + 1, pos.col..pos.col + 1);
    let cell = cell.ok()?;
    let at = cell.merge_at(pos.row, pos.col).map_or(pos, |m| m.anchor);
    let href = &cell.links(at.row, at.col).first()?.href;
    let Some(place) = href.strip_prefix('#') else {
        return Some(if grind_core::is_web_or_mail(href) {
            Ok(Goes::Out(href.clone()))
        } else {
            Err(tr!(
                "grind opens web and mail addresses only, not {href}",
                href = href
            ))
        });
    };
    let goes = linked_place(app, sheet, &place.replace("%20", " "));
    Some(goes.ok_or_else(|| tr!("{href} is no place in this document", href = href)))
}

/// Where a link's `Data.B2`, `$'My Data'.$B$2`, `Data!B2`, `total` or `Data` is. A word that is a
/// name and a sheet both is neither: LibreOffice's answer is not measured
/// (`doc/ods-format.md` §3.10).
fn linked_place(app: &App, sheet: usize, place: &str) -> Option<Goes> {
    let named = app
        .names()
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(place));
    let whole = a1::sheet(app, place.trim_start_matches('$').trim_matches('\'')).ok();
    let place = match (named, whole) {
        (Some(_), Some(_)) => return None,
        (Some((_, expression)), None) => strip_brackets(&expression).to_owned(),
        (None, Some(sheet)) => return Some(Goes::Here(sheet, Selection::default())),
        // Excel's spelling, which an import leaves in no link but another program may.
        (None, None) => match place.rsplit_once('!') {
            Some((sheet, cell)) => format!("{sheet}.{cell}"),
            None => place.to_owned(),
        },
    };
    let reference = a1::parse(&place).ok()?;
    let (sheet, start, end) = a1::resolve_in(app, sheet, &reference).ok()?;
    let selection = Selection {
        anchor: end,
        active: start,
    };
    Some(Goes::Here(sheet, selection))
}

/// [`status`], or a lone error cell's [`error_cause`], after a lone cell's [`note`], then how the document spells a number
/// (`locale::badge`, `1.234,5 · de-DE`), for a status bar with one string.
pub fn status_and_numbers(app: &App, sheet: usize, selection: Selection) -> String {
    let badge = crate::locale::badge(app.locale().as_ref());
    let said = match error_cause(app, sheet, selection) {
        Some((why, ..)) => why,
        None => status(app, sheet, selection),
    };
    let note = note(app, sheet, selection).unwrap_or_default();
    [note, said, badge]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("  \u{00b7}  ")
}

/// The defined name covering exactly this selection, if any. Exactly: a name inside which the
/// selection merely sits would move the selection if typed back.
fn name_of(app: &App, sheet: usize, selection: Selection) -> Option<String> {
    let want = selection.rect();
    app.names().into_iter().find_map(|(name, expression)| {
        let reference = a1::parse(strip_brackets(&expression)).ok()?;
        let (found, start, end) = a1::resolve(app, &reference).ok()?;
        (found == sheet && (start, end) == want).then_some(name)
    })
}

/// The formula bar's reading of the active cell through its names — `=tax_rate*subtotal` where
/// `shown` is `=B2*B7` — or `None` when there is no formula or no name in it. For showing only; an
/// edit edits `shown`.
pub fn named_reading(app: &App, sheet: usize, at: crate::Pos, shown: &str) -> Option<String> {
    app.named_formula(sheet, at)
        .ok()
        .flatten()
        .filter(|reading| reading != shown)
}

/// Where a typed address or name points, as a selection; `None` when it is not a place on this
/// sheet, and a shell puts the old text back.
pub fn locate(app: &App, sheet: usize, text: &str) -> Option<Selection> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    // A defined name first; a name that is also an address is refused when defined.
    let expression = app
        .names()
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(text))
        .map(|(_, expression)| expression);
    let reference = match &expression {
        Some(expression) => a1::parse(strip_brackets(expression)).ok()?,
        // A bare word is a whole column to the grammar (`foo` is column 4460), which would leave
        // no three-letter word as a name. A name box reads `A1` and `Data.B2` as places, `A:A` and
        // `3:3` as a whole column or row, and `foo` as a name.
        None => match a1::parse(text).ok()? {
            reference if text.contains(':') || is_a_cell(&reference) => reference,
            _ => return None,
        },
    };
    let (found, start, end) = a1::resolve_in(app, sheet, &reference).ok()?;
    // A name on another sheet is refused rather than landing on the wrong sheet. The active cell
    // is the range's start, which the grid scrolls into view.
    (found == sheet).then_some(Selection {
        anchor: end,
        active: start,
    })
}

/// Whether a reference names both axes at both ends: `A1` is a place, `A` a word.
fn is_a_cell(reference: &crate::formula::lex::Reference) -> bool {
    std::iter::once(&reference.start)
        .chain(reference.end.as_ref())
        .all(|end| end.row.is_some() && end.col.is_some())
}

/// A stored definition without ODF's brackets, for `a1::parse`.
fn strip_brackets(expression: &str) -> &str {
    expression
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(expression)
}

/// The row that names the columns and the column that names the rows, where the sheet has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Headings {
    pub row: Option<u32>,
    pub col: Option<u32>,
}

impl Headings {
    /// The last frozen row, else a filter's, else the first where it reads as one; the first
    /// frozen column.
    #[must_use]
    pub fn of(app: &App, sheet: usize) -> Headings {
        let (rows, cols) = app.frozen(sheet).unwrap_or_default();
        let row = rows
            .checked_sub(1)
            .or_else(|| {
                let filter = app.filter(sheet).ok()??;
                filter.contains_header.then_some(filter.start.row)
            })
            .or_else(|| app.first_row_is_header(sheet).then_some(0));
        Headings {
            row,
            col: (cols > 0).then_some(0),
        }
    }

    /// What column `col` is called: `B, Amount`, or its letter alone.
    #[must_use]
    pub fn column(self, app: &App, sheet: usize, col: u32) -> String {
        let letter = crate::formula::lex::column_name(col);
        called(app, sheet, letter, self.row.map(|row| Pos::new(row, col)))
    }

    /// What row `row` is called: `5, Rent`, or its number alone.
    #[must_use]
    pub fn row(self, app: &App, sheet: usize, row: u32) -> String {
        let number = (row + 1).to_string();
        called(app, sheet, number, self.col.map(|col| Pos::new(row, col)))
    }
}

fn called(app: &App, sheet: usize, place: String, heading: Option<Pos>) -> String {
    let text = heading.and_then(|at| {
        let view = app
            .get_viewport(sheet, at.row..at.row + 1, at.col..at.col + 1)
            .ok()?;
        view.text(at.row, at.col).map(str::to_owned)
    });
    match text.filter(|text| !text.trim().is_empty()) {
        Some(text) => format!("{place}, {text}"),
        None => place,
    }
}

/// What there is to know about the cell at `at` besides its text, a sentence each: that a formula
/// made it, its comment, its links, what its rule tells whoever types, and with an overlay on what
/// that shows in colour.
#[must_use]
pub fn about(app: &App, sheet: usize, view: &Viewports, at: Pos) -> Vec<String> {
    let mut said = Vec::new();
    if let Some(role) = view.role(at.row, at.col) {
        said.push(grind_core::said(role.name()).to_owned());
    } else if app
        .formula(sheet, at)
        .is_ok_and(|formula| formula.is_some())
    {
        said.push(tr!("formula").to_owned());
    }
    if let Some(name) = view.name_at(at.row, at.col) {
        said.push(tr!("named {name}", name = name));
    }
    if let Some(comment) = view.comment(at.row, at.col) {
        said.push(tr!("Comment: {text}", text = comment.text));
    }
    for link in view.links(at.row, at.col) {
        said.push(tr!("Link to {address}", address = link.href));
    }
    said.extend(help(app, sheet, at));
    for finding in view.findings(at.row, at.col) {
        said.push(finding.message.clone());
    }
    said
}

/// What a move to `selection`'s active cell says, for a grid whose cells a screen reader cannot
/// visit: where it is, what it shows — "empty" rather than silence — and [`about`] it. The heading
/// of its column or row comes first when the move from `before` went to another one.
#[must_use]
pub fn announcement(
    app: &App,
    sheet: usize,
    before: Option<Pos>,
    selection: Selection,
    overlays: Overlays,
) -> String {
    let headings = Headings::of(app, sheet);
    sentence(app, sheet, headings, before, selection, overlays)
}

/// [`announcement`], for who knows the headings already.
fn sentence(
    app: &App,
    sheet: usize,
    headings: Headings,
    before: Option<Pos>,
    selection: Selection,
    overlays: Overlays,
) -> String {
    let at = selection.active;
    let entered = [
        (headings.row.filter(|&row| row != at.row))
            .filter(|_| before.is_none_or(|before| before.col != at.col))
            .map(|row| Pos::new(row, at.col)),
        (headings.col.filter(|&col| col != at.col))
            .filter(|_| before.is_none_or(|before| before.row != at.row))
            .map(|col| Pos::new(at.row, col)),
    ];
    let address = a1::format(None, at);
    let place = (entered.into_iter()).fold(address.clone(), |place, heading| {
        called(app, sheet, place, heading)
    });
    let Ok(view) = app.get_viewports(
        sheet,
        std::slice::from_ref(&(at.row..at.row + 1)),
        std::slice::from_ref(&(at.col..at.col + 1)),
        overlays,
    ) else {
        return place;
    };
    let text = view.text(at.row, at.col).filter(|text| !text.is_empty());
    let mut said = text.map_or_else(
        || tr!("{place}, empty", place = place),
        |text| format!("{place}, {text}"),
    );
    let name = Some(name_box(app, sheet, selection)).filter(|name| *name != address);
    let mut more: Vec<String> = (name.iter())
        .map(|name| tr!("named {name}", name = name))
        .collect();
    more.extend(about(app, sheet, &view, at));
    more.dedup();
    for more in more {
        said.push_str(". ");
        said.push_str(&more);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Pos, RecalcMode};

    /// A column of numbers with a label over it, which is enough for every aggregate and for the
    /// clamp.
    fn book() -> App {
        let app = App::new();
        app.enter(0, Pos::new(0, 1), "Widgets", RecalcMode::Document)
            .unwrap();
        for (row, value) in [(1, "10"), (2, "20"), (3, "30")] {
            app.enter(0, Pos::new(row, 1), value, RecalcMode::Document)
                .unwrap();
        }
        app
    }

    /// Define a name over an address in the spelling a definition needs (`a1::as_definition`).
    fn name(app: &App, name: &str, address: &str) {
        let reference = a1::parse(address).unwrap();
        let definition = a1::as_definition(app, &reference).unwrap();
        app.set_name(name, &definition).unwrap();
    }

    fn from(a: (u32, u32), b: (u32, u32)) -> Selection {
        Selection {
            anchor: Pos::new(a.0, a.1),
            active: Pos::new(b.0, b.1),
        }
    }

    /// A link into the document is its cells, a sheet's start or a name; the web and mail are the
    /// platform's, and nothing else is opened.
    #[test]
    fn a_link_goes_into_the_document_or_to_the_web() {
        let app = book();
        let second = app.add_sheet("My Data").unwrap();
        name(&app, "total", "Sheet1.B2:B4");
        let at = Pos::new(9, 0);
        let goes = |to: &str| {
            app.set_link(0, at, Some(to), Some("there")).unwrap();
            follow(&app, 0, at).unwrap()
        };
        let here = |sheet, start, end| Ok(Goes::Here(sheet, from(end, start)));
        for to in ["#'My Data'.B2", "#$'My Data'.$B$2", "#'My Data'!B2"] {
            assert_eq!(goes(to), here(second, (1, 1), (1, 1)), "{to}");
        }
        assert_eq!(goes("#My Data"), here(second, (0, 0), (0, 0)));
        assert_eq!(goes("#total"), here(0, (1, 1), (3, 1)));
        assert_eq!(goes("#C3"), here(0, (2, 2), (2, 2)));
        assert_eq!(
            goes("https://e.org/"),
            Ok(Goes::Out("https://e.org/".to_owned()))
        );
        for to in [
            "javascript:x",
            "file:///etc/passwd",
            "other.ods",
            "#Nowhere.A1",
        ] {
            assert!(goes(to).is_err(), "{to}");
        }
        assert!(
            note(&app, 0, Selection::at(at))
                .unwrap()
                .contains("#Nowhere.A1")
        );
        assert_eq!(follow(&app, 0, Pos::new(0, 0)), None);
        // One word, two places.
        let _ = app.rename_sheet(second, "total");
        assert!(goes("#total").is_err());
    }

    /// An address that names no sheet is on the one in front.
    #[test]
    fn a_bare_address_is_found_on_a_later_sheet() {
        let app = book();
        let second = app.add_sheet("Two").unwrap();
        for text in ["C4", "Two.C4"] {
            let to = locate(&app, second, text).unwrap();
            assert_eq!(to.active, Pos::new(3, 2), "{text}");
        }
        assert_eq!(locate(&app, second, "B2:C4").unwrap().cells(), 6);
        assert_eq!(locate(&app, 0, "Two.C4"), None);
    }

    #[test]
    fn one_cell_leaves_the_status_bar_quiet() {
        let app = book();
        assert_eq!(status(&app, 0, Selection::at(Pos::new(1, 1))), "");
        assert!(status(&app, 0, from((1, 1), (3, 1))).contains("Sum 60"));
    }

    /// A column header selects a million rows; the evaluator gets the used extent's range.
    #[test]
    fn a_whole_column_selection_is_clamped_to_what_is_used() {
        let text = status(&book(), 0, Selection::whole_col(1));
        assert!(text.starts_with("B1:B1048576"), "{text}");
        assert!(text.contains("Sum 60"), "{text}");
    }

    #[test]
    fn the_name_box_shows_a_name_only_when_the_selection_is_exactly_it() {
        let app = book();
        assert_eq!(name_box(&app, 0, Selection::at(Pos::new(3, 1))), "B4");
        name(&app, "widgets", "B2:B4");
        assert_eq!(name_box(&app, 0, from((1, 1), (3, 1))), "widgets");
        // One cell short of it is not it, and the box falls back to the *active* cell.
        assert_eq!(name_box(&app, 0, from((1, 1), (2, 1))), "B3");
    }

    #[test]
    fn an_address_is_a_place_and_a_range_is_selected_from_the_top() {
        let app = book();
        let to = locate(&app, 0, "C7").unwrap();
        assert_eq!(to.active, Pos::new(6, 2));
        assert!(to.is_single());
        assert_eq!(locate(&app, 0, "  c7 ").unwrap().active, Pos::new(6, 2));
        let range = locate(&app, 0, "B2:C4").unwrap();
        assert_eq!(
            range.active,
            Pos::new(1, 1),
            "the active cell is the top left"
        );
        assert_eq!(range.rect(), (Pos::new(1, 1), Pos::new(3, 2)));
    }

    /// A word is a name, an address a place, and a whole column must be asked for as a range.
    #[test]
    fn a_word_is_a_name_and_a_column_has_to_be_asked_for_as_a_range() {
        let app = book();
        for word in ["widgets", "foo", "abc", "Total", "B"] {
            assert_eq!(
                locate(&app, 0, word),
                None,
                "{word} is a name, not a column"
            );
        }
        name(&app, "widgets", "B2:B4");
        assert_eq!(
            locate(&app, 0, "widgets").unwrap().rect(),
            (Pos::new(1, 1), Pos::new(3, 1))
        );
        assert_eq!(
            locate(&app, 0, "B:B").unwrap().rect(),
            (Pos::new(0, 1), Pos::new(3, 1)),
            "a column, clamped to the used extent"
        );
    }

    #[test]
    fn a_formula_is_read_through_its_names_only_when_it_uses_one() {
        let app = book();
        let recalc = crate::RecalcMode::Document;
        app.enter(0, Pos::new(5, 1), "=[.B2]*2", recalc).unwrap();
        let shown = app.input_text(0, Pos::new(5, 1)).unwrap();
        assert_eq!(named_reading(&app, 0, Pos::new(5, 1), &shown), None);
        name(&app, "tax_rate", "B2");
        assert_eq!(
            named_reading(&app, 0, Pos::new(5, 1), &shown).as_deref(),
            Some("=tax_rate*2")
        );
        assert_eq!(
            named_reading(&app, 0, Pos::new(1, 1), "10"),
            None,
            "a value"
        );
    }

    #[test]
    fn nonsense_goes_nowhere() {
        let app = book();
        for text in ["", "   ", "!!", "A0", "Sheet9.A1"] {
            assert_eq!(locate(&app, 0, text), None, "{text:?}");
        }
    }

    /// A lone cell's comment is ahead of what else the bar says, cut to a line; a range has none.
    #[test]
    fn a_comment_is_said_for_a_lone_cell() {
        let app = book();
        let at = Selection::at(Pos::new(1, 1));
        assert_eq!(note(&app, 0, at), None);
        let said = crate::Comment {
            text: format!("check\nthe {}", "rate ".repeat(40)),
            author: Some("Ada".to_owned()),
            date: Some("2026-03-04T09:30:00".to_owned()),
            shown: false,
        };
        assert!(said.said().starts_with("Ada, 2026-03-04 09:30\ncheck\nthe"));
        app.set_comment(0, at.active, Some(said)).unwrap();
        let line = note(&app, 0, at).unwrap();
        assert!(line.starts_with("Ada: check the rate rate"), "{line}");
        assert!(
            line.ends_with('\u{2026}') && line.chars().count() <= 81,
            "{line}"
        );
        assert!(status_and_numbers(&app, 0, at).starts_with(&line));
        let wide = Selection {
            anchor: Pos::new(1, 1),
            active: Pos::new(2, 1),
        };
        assert_eq!(note(&app, 0, wide), None);
    }

    fn table() -> App {
        let app = App::new();
        for (row, cells) in [["Item", "Amount"], ["Rent", "900"], ["Food", "=[.B2]/2"]]
            .iter()
            .enumerate()
        {
            for (col, text) in cells.iter().enumerate() {
                let at = Pos::new(row as u32, col as u32);
                app.enter(0, at, text, RecalcMode::Document).unwrap();
            }
        }
        app
    }

    fn at(row: u32, col: u32) -> Selection {
        Selection {
            anchor: Pos::new(row, col),
            active: Pos::new(row, col),
        }
    }

    #[test]
    fn a_column_and_a_row_are_called_after_their_headings() {
        let app = table();
        let found = Headings::of(&app, 0);
        assert_eq!((found.row, found.col), (Some(0), None), "the first row");
        assert_eq!(found.column(&app, 0, 1), "B, Amount");
        assert_eq!(found.column(&app, 0, 2), "C", "nothing above it");
        assert_eq!(found.row(&app, 0, 1), "2");

        app.set_frozen(0, 2, 1).unwrap();
        let frozen = Headings::of(&app, 0);
        assert_eq!((frozen.row, frozen.col), (Some(1), Some(0)), "the last");
        assert_eq!(frozen.column(&app, 0, 1), "B, 900");
        assert_eq!(frozen.row(&app, 0, 2), "3, Food");

        assert_eq!(Headings::of(&App::new(), 0), Headings::default());
    }

    #[test]
    fn a_move_says_where_it_went_and_what_is_there() {
        let app = table();
        let none = Overlays::NONE;
        assert_eq!(
            announcement(&app, 0, Some(Pos::new(8, 1)), at(1, 1), none),
            "B2, 900"
        );
        assert_eq!(
            announcement(&app, 0, Some(Pos::new(8, 1)), at(2, 1), none),
            "B3, 450. formula"
        );
        assert_eq!(
            announcement(&app, 0, Some(Pos::new(8, 1)), at(5, 5), none),
            "F6, empty"
        );
        app.set_name("rent", "[$Sheet1.$B$2]").unwrap();
        assert_eq!(
            announcement(&app, 0, Some(Pos::new(8, 1)), at(1, 1), none),
            "B2, 900. named rent"
        );

        app.set_frozen(0, 1, 1).unwrap();
        let from = |row, col| Some(Pos::new(row, col));
        for (before, said) in [
            (None, "B2, Amount, Rent, 900. named rent"),
            (from(1, 0), "B2, Amount, 900. named rent"),
            (from(2, 1), "B2, Rent, 900. named rent"),
            (from(1, 1), "B2, 900. named rent"),
        ] {
            assert_eq!(announcement(&app, 0, before, at(1, 1), none), said);
        }
        let on_it = announcement(&app, 0, None, at(0, 1), none);
        assert_eq!(on_it, "B1, Item, Amount", "a heading is not said twice");
    }
}
