// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Addressing — the only 0↔1 conversion in the spreadsheet, and the module every shell addresses
//! cells through.
//!
//! An address as a person writes it is ODF reference syntax without brackets: `A1`, `$B$7`,
//! `A1:D20`, `Data.B2`, `'Q3 Actuals'.A1:.C9`. [`parse`] wraps it in `[…]` and hands it to the
//! formula lexer, so a shell and a formula cannot disagree about an address, and `A:A` works
//! because §5.8 defines it. `lex::Axis` is already 0-based; the outbound `+ 1` in [`format()`] is
//! the one index arithmetic here.

use crate::formula::lex::{self, Reference, Token};
use crate::{App, Error, Pos, Result};
use grind_core::tr;

/// A user's address as a reference. Each end gets the leading `.` a same-sheet ODF reference
/// needs, unless it names a sheet, so `Data.B2:C3` becomes `[Data.B2:.C3]` and the second end
/// inherits the sheet (§5.8).
pub fn parse(addr: &str) -> Result<Reference> {
    if addr.trim().is_empty() {
        return Err(Error::Formula(tr!("empty address").to_owned()));
    }
    let bracketed: Vec<String> = split_range(addr)
        .into_iter()
        .map(|part| match part.rfind('.') {
            // A sheet name is kept as typed; only the cell is case-folded.
            Some(dot) => format!("{}{}", &part[..=dot], part[dot + 1..].to_uppercase()),
            None => format!(".{}", part.to_uppercase()),
        })
        .collect();
    let source = format!("[{}]", bracketed.join(":"));
    parse_bracketed(&source).map_err(|e| Error::Formula(format!("{addr}: {e}")))
}

/// A reference already spelled the way the lexer wants it — `[Sheet1.B3:Sheet1.B9]` — with no
/// case-folding or quote-splitting. For a chart's `table:cell-range-address` (rng:382), which has
/// a formula reference's shape without the brackets.
pub fn parse_bracketed(source: &str) -> Result<Reference> {
    let tokens = lex::lex(source).map_err(|e| Error::Formula(e.to_string()))?;
    match tokens.as_slice() {
        [Token::Ref(reference)] => Ok(reference.clone()),
        _ => Err(Error::Formula(tr!(
            "{source}: not a cell address or range",
            source = source
        ))),
    }
}

/// Split on the `:` that separates the two ends of a range, ignoring one inside a quoted
/// sheet name — `'Q3: Actuals'.A1` is one end, not two.
fn split_range(addr: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut quoted = false;
    for c in addr.chars() {
        match c {
            '\'' => {
                quoted = !quoted;
                parts.last_mut().expect("never empty").push(c);
            }
            ':' if !quoted => parts.push(String::new()),
            _ => parts.last_mut().expect("never empty").push(c),
        }
    }
    parts
}

/// The sheet a reference names, and the inclusive cell range it covers. A missing axis is a whole
/// column or row (§5.8), clamped to the used extent as the evaluator does.
///
/// A reference past the end of the sheet is refused here rather than in the lexer, which must
/// parse whatever a foreign file says (R5). It must be asked: a bare word is a whole column, and
/// `SALES` is column 8708380.
pub fn resolve(app: &App, reference: &Reference) -> Result<(usize, Pos, Pos)> {
    resolve_in(app, 0, reference)
}

/// [`resolve`] for a caller that knows which sheet an unqualified address means — a generator
/// filling one sheet of several, a dialog on the sheet in front of somebody. `resolve` reads
/// `B2:B7` as the first sheet's; a reference naming a sheet wins either way.
pub fn resolve_in(app: &App, sheet: usize, reference: &Reference) -> Result<(usize, Pos, Pos)> {
    let sheet = match reference.start.sheet.as_deref() {
        Some(name) => sheet_index(app, Some(name))?,
        None => sheet,
    };
    if reference.source.is_some() {
        return Err(Error::Formula(
            tr!("external document references are out of scope").to_owned(),
        ));
    }
    app.sheet_name(sheet)?;
    let (start, stop) = corners(reference, || app.used_extent(sheet))?;
    Ok((sheet, start, stop))
}

/// The first and last cell of a reference. `extent` walks every cell the sheet formats, so only a
/// whole column or row asks for it: a script that formats cell by cell resolves one address each.
fn corners(
    reference: &Reference,
    extent: impl FnOnce() -> Result<(u32, u32)>,
) -> Result<(Pos, Pos)> {
    let end = reference.end.as_ref().unwrap_or(&reference.start);
    let (rows, cols) = if end.row.is_some() && end.col.is_some() {
        (0, 0)
    } else {
        extent()?
    };
    // A whole column starts at row 0 and ends at the last used row; likewise a whole row.
    let start = Pos::new(axis(reference.start.row, 0), axis(reference.start.col, 0));
    let stop = Pos::new(
        axis(end.row, rows.saturating_sub(1)),
        axis(end.col, cols.saturating_sub(1)),
    );
    for pos in [start, stop] {
        on_sheet(pos).map_err(Error::Formula)?;
    }
    Ok((start, stop))
}

/// [`resolve`] for what a sheet prints: a whole column or row reaches to the sheet's end, not to
/// the last cell in use, so what is written below it later prints too.
pub fn resolve_whole(app: &App, reference: &Reference) -> Result<(usize, Pos, Pos)> {
    let (sheet, start, mut stop) = resolve(app, reference)?;
    let end = reference.end.as_ref().unwrap_or(&reference.start);
    if end.row.is_none() {
        stop.row = crate::MAX_ROWS - 1;
    }
    if end.col.is_none() {
        stop.col = crate::MAX_COLS - 1;
    }
    Ok((sheet, start, stop))
}

/// A rectangle as a person writes it, the inverse of [`resolve_whole`]: `B2`, `A1:D20`, `A:D`,
/// `1:2`.
#[must_use]
pub fn range(start: Pos, end: Pos) -> String {
    if (start.row, end.row) == (0, crate::MAX_ROWS - 1) {
        format!(
            "{}:{}",
            lex::column_name(start.col),
            lex::column_name(end.col)
        )
    } else if (start.col, end.col) == (0, crate::MAX_COLS - 1) {
        format!("{}:{}", start.row + 1, end.row + 1)
    } else if start == end {
        format(None, start)
    } else {
        format!("{}:{}", format(None, start), format(None, end))
    }
}

/// Whether a sheet has a cell at `pos`, and what to say when it does not.
pub(crate) fn on_sheet(pos: Pos) -> std::result::Result<Pos, String> {
    if pos.row < crate::MAX_ROWS && pos.col < crate::MAX_COLS {
        Ok(pos)
    } else {
        Err(tr!(
            "{cell} is past the end of the sheet",
            cell = format_pos(pos)
        ))
    }
}

/// The cells a formula is nothing but a reference to, by itself or through a name.
pub(crate) fn referred(app: &App, formula: &str) -> Option<Reference> {
    let names = app.names();
    let named = names
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(formula));
    let formula = named.map_or(formula, |(_, to)| to.trim_prefix('='));
    match crate::formula::parse::parse(formula) {
        Ok(crate::formula::parse::Expr::Ref(cells)) => Some(cells),
        _ => None,
    }
}

/// The cells somebody names, by one of the document's names or by their address, which means
/// `sheet`'s where it names no other.
pub fn cells_named(app: &App, sheet: usize, text: &str) -> Result<crate::Footprint> {
    let text = text.trim();
    let cells = referred(app, text).or_else(|| parse(text).ok());
    let found = cells.and_then(|cells| resolve_in(app, sheet, &cells).ok());
    let (sheet, start, end) = found.ok_or_else(|| {
        Error::BadSheet(tr!(
            "{text} is neither a range of cells nor the name of one",
            text = text
        ))
    })?;
    Ok(crate::Footprint { sheet, start, end })
}

/// A position for an error message, without pretending a column past `XFD` has a name.
fn format_pos(pos: Pos) -> String {
    if pos.col < crate::MAX_COLS {
        format(None, pos)
    } else {
        format!("column {}", pos.col + 1)
    }
}

fn axis(a: Option<lex::Axis>, whole: u32) -> u32 {
    a.map_or(whole, |a| a.index)
}

/// A sheet by name, through the same lookup as a cell reference.
pub fn sheet(app: &App, name: &str) -> Result<usize> {
    sheet_index(app, Some(name))
}

/// Sheet names match case-insensitively, as they do in a formula.
fn sheet_index(app: &App, name: Option<&str>) -> Result<usize> {
    let Some(name) = name else {
        return Ok(0);
    };
    (0..app.sheet_count())
        .find(|&i| {
            app.sheet_name(i)
                .is_ok_and(|n| n.eq_ignore_ascii_case(name))
        })
        .ok_or_else(|| Error::BadSheet(tr!("no such sheet: {name}", name = name)))
}

/// A position as a user reads it. The only `+ 1` anywhere.
#[must_use]
pub fn format(sheet: Option<&str>, pos: Pos) -> String {
    let cell = format!("{}{}", lex::column_name(pos.col), pos.row + 1);
    match sheet {
        Some(name) => format!("{name}.{cell}"),
        None => cell,
    }
}

/// One cell as a file spells an address outside a formula: `Sheet1.B2`, `'My Sheet'.B2`.
pub(crate) fn address(sheet: &str, pos: Pos) -> String {
    let mut cell = reference(Some(sheet), pos, pos).start;
    cell.sheet_absolute = false;
    cell.to_string()
}

/// An area as a user reads it, its sheet named: `Data.B2`, `Data.B2:C9`.
pub fn area(app: &App, area: &crate::formula::eval::Area) -> Result<String> {
    let start = Pos::new(area.rows.start, area.cols.start);
    let end = Pos::new(area.rows.end - 1, area.cols.end - 1);
    let first = format(Some(&app.sheet_name(area.sheet)?), start);
    Ok(if start == end {
        first
    } else {
        format!("{first}:{}", format(None, end))
    })
}

/// A footprint as a user reads it: `B4`, `A1:C3`, `rows 4–6`, `column C`.
#[must_use]
pub fn place(footprint: &crate::Footprint) -> String {
    let (start, end) = (footprint.start, footprint.end);
    let span = |a: String, b: String| if a == b { a } else { format!("{a}–{b}") };
    if start.col == 0 && end.col >= crate::MAX_COLS - 1 {
        let rows = span((start.row + 1).to_string(), (end.row + 1).to_string());
        return if start.row == end.row {
            tr!("row {row}", row = rows)
        } else {
            tr!("rows {rows}", rows = rows)
        };
    }
    if start.row == 0 && end.row >= crate::MAX_ROWS - 1 {
        let cols = span(lex::column_name(start.col), lex::column_name(end.col));
        return if start.col == end.col {
            tr!("column {column}", column = cols)
        } else {
            tr!("columns {columns}", columns = cols)
        };
    }
    if start == end {
        format(None, start)
    } else {
        format!("{}:{}", format(None, start), format(None, end))
    }
}

/// A reference as a name has to be written: sheet-qualified and absolute on every axis. Without a
/// sheet, a name would resolve against whichever sheet uses it; relative, it would shift with the
/// formula. §5.11 names are document-level, and LibreOffice writes them so. An unqualified address
/// means the first sheet.
pub fn as_definition(app: &App, reference: &Reference) -> Result<String> {
    if reference.source.is_some() {
        return Err(Error::Formula(
            tr!("external document references are out of scope").to_owned(),
        ));
    }
    let default = app.sheet_name(0)?;
    let mut out = reference.clone();
    for end in [Some(&mut out.start), out.end.as_mut()]
        .into_iter()
        .flatten()
    {
        if end.sheet.is_none() {
            end.sheet = Some(default.clone());
        }
        end.sheet_absolute = true;
        for axis in [end.col.as_mut(), end.row.as_mut()].into_iter().flatten() {
            axis.absolute = true;
        }
    }
    Ok(out.to_string())
}

/// What a user typed for a name's definition, as an expression [`App::set_name`] takes: a leading
/// `=` means a formula, anything else an address — `set`'s rule.
pub fn definition(app: &App, target: &str) -> Result<String> {
    let target = target.trim();
    if let Some(formula) = target.strip_prefix('=') {
        Ok(formula.to_owned())
    } else {
        // Brackets are accepted, so a definition shown as stored can be typed back.
        let bare = target
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .unwrap_or(target);
        as_definition(app, &parse(bare)?)
    }
}

/// The reference covering a rectangle a user pointed at: relative on every axis, as a typed
/// reference is unless it has a `$`. [`crate::formula::display::reference_text`] prints it as a
/// formula bar shows it.
#[must_use]
pub fn reference(sheet: Option<&str>, start: Pos, end: Pos) -> Reference {
    let cell = |pos: Pos| lex::CellRef {
        sheet: sheet.map(str::to_owned),
        sheet_absolute: sheet.is_some(),
        col: Some(lex::Axis {
            index: pos.col,
            absolute: false,
        }),
        row: Some(lex::Axis {
            index: pos.row,
            absolute: false,
        }),
    };
    Reference {
        source: None,
        start: cell(start),
        // One cell is one end: `[.B2]`, never `[.B2:.B2]`, which is what a user reads back.
        end: (start != end).then(|| cell(end)),
    }
}

/// Whether a reference names exactly one cell — what `get` needs and `view` does not.
#[must_use]
pub fn is_single(reference: &Reference) -> bool {
    reference.end.is_none() && reference.start.row.is_some() && reference.start.col.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(addr: &str) -> Reference {
        parse(addr).expect(addr)
    }

    #[test]
    fn a_bare_address_gains_the_dot_odf_wants() {
        let r = at("A1");
        assert_eq!(r.start.sheet, None);
        assert_eq!(r.start.col.unwrap().index, 0);
        assert_eq!(r.start.row.unwrap().index, 0, "A1 is row 0 in the core");
        assert!(r.end.is_none());
        assert!(is_single(&r));
    }

    #[test]
    fn only_a_whole_column_or_row_asks_how_far_the_sheet_goes() {
        let asked = |addr: &str| {
            let mut times = 0;
            let cells = corners(&at(addr), || {
                times += 1;
                Ok((10, 4))
            });
            (times, cells.expect(addr))
        };
        assert_eq!(asked("B7"), (0, (Pos::new(6, 1), Pos::new(6, 1))));
        assert_eq!(asked("A1:D20"), (0, (Pos::new(0, 0), Pos::new(19, 3))));
        assert_eq!(asked("B:B"), (1, (Pos::new(0, 1), Pos::new(9, 1))));
        assert_eq!(asked("2:3"), (1, (Pos::new(1, 0), Pos::new(2, 3))));
    }

    #[test]
    fn a_sheet_that_is_not_there_is_refused_for_one_cell_too() {
        let app = App::new();
        assert!(matches!(
            resolve_in(&app, 1, &at("A1")),
            Err(Error::NoSuchSheet(1))
        ));
    }

    #[test]
    fn absolutes_and_ranges_come_from_the_lexer() {
        let r = at("$B$7");
        assert!(r.start.col.unwrap().absolute && r.start.row.unwrap().absolute);
        assert_eq!(r.start.col.unwrap().index, 1);
        assert_eq!(r.start.row.unwrap().index, 6);

        let r = at("A1:D20");
        assert_eq!(r.end.as_ref().unwrap().col.unwrap().index, 3);
        assert_eq!(r.end.as_ref().unwrap().row.unwrap().index, 19);
        assert!(!is_single(&r));
    }

    #[test]
    fn the_second_end_of_a_range_inherits_the_first_sheet() {
        // §5.8. The CLI writes `[Data.B2:.C3]`; the lexer fills the sheet in.
        let r = at("Data.B2:C3");
        assert_eq!(r.start.sheet.as_deref(), Some("Data"));
        assert_eq!(r.end.as_ref().unwrap().sheet.as_deref(), Some("Data"));
    }

    #[test]
    fn a_quoted_sheet_name_may_hold_spaces_dots_and_colons() {
        assert_eq!(
            at("'Q3 Actuals'.A1").start.sheet.as_deref(),
            Some("Q3 Actuals")
        );
        assert_eq!(
            at("'Q3.Actuals'.A1").start.sheet.as_deref(),
            Some("Q3.Actuals")
        );
        // The colon is inside the name, so this is one end and not a range.
        assert!(at("'Q3: Actuals'.A1").end.is_none());
    }

    /// Only the cell half is case-folded; a sheet name is a name.
    #[test]
    fn the_cell_may_be_typed_in_lower_case_but_the_sheet_keeps_its_own() {
        assert_eq!(at("b2"), at("B2"));
        assert_eq!(at("$b$2"), at("$B$2"));
        assert_eq!(at("data.b2").start.sheet.as_deref(), Some("data"));
        assert_eq!(at("data.b2").start.col.unwrap().index, 1);
        assert_eq!(at("'my sheet'.a1").start.sheet.as_deref(), Some("my sheet"));
    }

    #[test]
    fn a_whole_column_has_no_row() {
        let r = at("A:A");
        assert!(r.start.row.is_none());
        assert!(!is_single(&r));
    }

    #[test]
    fn anything_that_is_not_an_address_is_rejected() {
        for bad in ["SUM(A1)", "", "  ", "1+1", "A1:B2:C3"] {
            assert!(parse(bad).is_err(), "{bad} should not parse as an address");
        }
    }

    /// `SALES` parses as a whole column, but column 8708380 is not on the sheet.
    #[test]
    fn a_reference_past_the_end_of_the_sheet_resolves_to_nothing() {
        let app = App::new();
        for word in ["SALES", "TOTAL", "ZZZZ"] {
            let reference = parse(word).expect("a bare word lexes as a whole column");
            assert!(
                resolve(&app, &reference).is_err(),
                "{word} is past the end of the sheet"
            );
        }
        // The last real cell is still reachable, and so is a whole column inside the sheet.
        assert!(resolve(&app, &at("XFD1048576")).is_ok());
        assert!(resolve(&app, &at("A:A")).is_ok());
    }

    #[test]
    fn formatting_is_the_inverse_of_parsing() {
        for addr in ["A1", "B7", "Z100", "AA1", "XFD1048576"] {
            let r = at(addr);
            let pos = Pos::new(r.start.row.unwrap().index, r.start.col.unwrap().index);
            assert_eq!(format(None, pos), addr);
        }
        assert_eq!(format(Some("Data"), Pos::new(1, 1)), "Data.B2");
    }

    /// `=` means a formula, anything else an address made sheet-qualified and absolute; a
    /// bracketed definition is accepted as it is.
    #[test]
    fn a_leading_equals_is_a_formula_and_everything_else_an_address() {
        let app = App::new();
        assert_eq!(definition(&app, "B2:B4").unwrap(), "[$Sheet1.$B$2:.$B$4]");
        assert_eq!(definition(&app, "=MAX(total)").unwrap(), "MAX(total)");
        assert_eq!(
            definition(&app, "[$Sheet1.$B$2:.$B$4]").unwrap(),
            "[$Sheet1.$B$2:.$B$4]"
        );
        assert!(definition(&app, "not an address").is_err());
    }

    #[test]
    fn a_place_past_the_sheet_is_refused_by_its_name() {
        let app = App::new();
        app.add_sheet("Second").unwrap();
        assert_eq!(sheet(&app, "second").unwrap(), 1);
        assert_eq!(sheet(&app, "Sheet1").unwrap(), 0);
        assert!(sheet(&app, "Third").is_err());
        let refused = |text: &str| resolve(&app, &at(text)).unwrap_err().to_string();
        assert_eq!(
            refused("XFD1048577"),
            "XFD1048577 is past the end of the sheet"
        );
        assert_eq!(refused("XFE1"), "column 16385 is past the end of the sheet");
        assert_eq!(
            resolve(&app, &at("XFD1048576")).unwrap().1,
            Pos::new(crate::MAX_ROWS - 1, crate::MAX_COLS - 1)
        );
    }

    #[test]
    fn a_footprint_is_named_as_it_would_be_said() {
        let last = (crate::MAX_ROWS - 1, crate::MAX_COLS - 1);
        for (start, end, name) in [
            ((3, 1), (3, 1), "B4"),
            ((0, 0), (2, 2), "A1:C3"),
            ((3, 0), (5, last.1), "rows 4–6"),
            ((3, 0), (3, last.1), "row 4"),
            ((0, 2), (last.0, 2), "column C"),
            ((0, 2), (last.0, 3), "columns C–D"),
            ((1, 2), (last.0, 2), "C2:C1048576"),
            ((3, 1), (3, last.1), "B4:XFD4"),
        ] {
            let footprint = crate::Footprint {
                sheet: 0,
                start: Pos::new(start.0, start.1),
                end: Pos::new(end.0, end.1),
            };
            assert_eq!(place(&footprint), name);
        }
    }
}
