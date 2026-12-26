// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The OpenFormula engine (ODF 1.4 Part 4). [`value`] is the value model everything else inherits
//! its correctness from.

pub(crate) mod array;
pub mod assist;
pub mod date;
pub mod display;
pub mod eval;
pub mod friendly;
pub mod funcs;
pub mod lex;
pub(crate) mod list;
pub mod parse;
pub mod rename;
pub(crate) mod rows;
pub(crate) mod serialize;
pub mod shift;
pub mod trace;
pub mod value;
pub(crate) mod wildcard;

pub use array::one_cell_array_is_plain;
use grind_core::tr;
pub(crate) use list::{Entry, ExprList};

/// What typing a formula refuses, with what to write instead: a formula that does not parse, a
/// cell address without its brackets, which would parse as a name `defined` does not know, and
/// Excel's name for a function ODF spells `COM.MICROSOFT.…` — the last two would read `#NAME?`.
pub fn check(input: &str, defined: impl Fn(&str) -> bool) -> Result<(), String> {
    if !input.starts_with('=') {
        return Ok(());
    }
    let expr = parse::parse(input).map_err(|e| e.to_string())?;
    let implemented = funcs::implemented();
    for name in funcs::used(input).unwrap_or_default() {
        let odf = format!("COM.MICROSOFT.{name}");
        if !implemented.contains(&name.as_str()) && implemented.contains(&odf.as_str()) {
            return Err(tr!(
                "{name} is Excel's name: an ODF formula writes it {odf}",
                name = name,
                odf = odf
            ));
        }
    }
    if let Some((sheet, cells)) = excel_sheet(&defined, &expr) {
        return Err(tr!(
            "{sheet}!{cells} is Excel's way to name a sheet; an ODF formula writes [{sheet}.{written}]",
            sheet = sheet,
            cells = cells,
            written = cells.replace(':', ":.")
        ));
    }
    match unbracketed(&defined, &expr) {
        Some(written) => Err(tr!(
            "{written} is not a reference in an ODF formula, which brackets every reference: write {right}",
            written = written,
            right = bracketed(&written)
        )),
        None => Ok(()),
    }
}

/// The first cell-shaped name in `expr` that is not `defined`, as written: `S2`,
/// `Data.S2`, or a range of two of them, `S2:S3`.
fn unbracketed(defined: &impl Fn(&str) -> bool, expr: &parse::Expr) -> Option<String> {
    use parse::Expr;
    let cell = |e: &Expr| match e {
        Expr::Name(n) if display::reads_as_reference(n) && !defined(n) => Some(n.clone()),
        _ => None,
    };
    match expr {
        Expr::Binary(lex::Op::Range, a, b) => match (cell(a), cell(b)) {
            (Some(a), Some(b)) => Some(format!("{a}:{b}")),
            _ => unbracketed(defined, a).or_else(|| unbracketed(defined, b)),
        },
        Expr::Binary(_, a, b) => unbracketed(defined, a).or_else(|| unbracketed(defined, b)),
        Expr::Name(_) => cell(expr),
        Expr::Call { args, .. } => args.iter().find_map(|arg| unbracketed(defined, arg)),
        Expr::Prefix(_, e) | Expr::Postfix(_, e) | Expr::Paren(e) => unbracketed(defined, e),
        _ => None,
    }
}

/// `Data!A1`, or `Data![.A1]` as display form converts it — Excel's sheet syntax, where `!` is
/// ODF's intersection and `Data` an undefined name. The sheet and the cells, as written.
fn excel_sheet(defined: &impl Fn(&str) -> bool, expr: &parse::Expr) -> Option<(String, String)> {
    use parse::Expr;
    match expr {
        Expr::Binary(lex::Op::Intersect, a, b) => match (a.as_ref(), b.as_ref()) {
            (Expr::Name(sheet), Expr::Ref(r)) if !defined(sheet) && r.start.sheet.is_none() => {
                Some((sheet.clone(), display::reference_text(r)))
            }
            (Expr::Name(sheet), Expr::Name(cell))
                if !defined(sheet) && display::reads_as_reference(cell) =>
            {
                Some((sheet.clone(), cell.to_uppercase()))
            }
            _ => excel_sheet(defined, a).or_else(|| excel_sheet(defined, b)),
        },
        Expr::Binary(_, a, b) => excel_sheet(defined, a).or_else(|| excel_sheet(defined, b)),
        Expr::Call { args, .. } => args.iter().find_map(|arg| excel_sheet(defined, arg)),
        Expr::Prefix(_, e) | Expr::Postfix(_, e) | Expr::Paren(e) => excel_sheet(defined, e),
        _ => None,
    }
}

/// `S2` → `[.S2]`, `Data.s2` → `[Data.S2]`, `S2:S3` → `[.S2:.S3]`.
fn bracketed(written: &str) -> String {
    let end = |e: &str| match e.rsplit_once('.') {
        Some((sheet, cell)) => format!("{sheet}.{}", cell.to_uppercase()),
        None => format!(".{}", e.to_uppercase()),
    };
    let ends: Vec<String> = written.split(':').map(end).collect();
    format!("[{}]", ends.join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What [`check`] says to write instead, `ok` when it refuses nothing. `Costs` and `Q1` are
    /// names here.
    fn instead(input: &str) -> String {
        let defined = |name: &str| ["Costs", "Q1"].contains(&name);
        match check(input, defined) {
            Ok(()) => "ok".to_owned(),
            Err(said) => said.rsplit(' ').next().unwrap_or_default().to_owned(),
        }
    }

    #[test]
    fn a_reference_without_its_brackets_is_found_wherever_it_stands() {
        for (input, written) in [
            ("S2", "ok"),
            ("=S2", "[.S2]"),
            ("=s2:s3", "[.S2:.S3]"),
            ("=Data.s2", "[Data.S2]"),
            ("=1+S2", "[.S2]"),
            ("=S2*2", "[.S2]"),
            ("=-S2", "[.S2]"),
            ("=S2%", "[.S2]"),
            ("=(S2)", "[.S2]"),
            ("=ABS(SUM(1;S2))", "[.S2]"),
            ("=S2:[.S3]", "[.S2]"),
            ("=[.S2]:S3", "[.S3]"),
            ("=Costs+Q1+total", "ok"),
            ("=[.S2]", "ok"),
        ] {
            assert_eq!(instead(input), written, "{input}");
        }
    }

    #[test]
    fn excels_way_to_name_a_sheet_is_found_wherever_it_stands() {
        for (input, written) in [
            ("=Data!s2", "[Data.S2]"),
            ("=Data![.S2]", "[Data.S2]"),
            ("=Data![.S2:.S3]", "[Data.S2:.S3]"),
            ("=1+Data!S2", "[Data.S2]"),
            ("=Data!S2+1", "[Data.S2]"),
            ("=-Data!S2", "[Data.S2]"),
            ("=(Data!S2)", "[Data.S2]"),
            ("=SUM(1;Data!S2)", "[Data.S2]"),
            // An intersection of names, or with a cell of a sheet named already.
            ("=Costs![.S2]", "ok"),
            ("=Costs!Q1", "ok"),
            ("=Costs!total", "ok"),
            ("=Data!total", "ok"),
            ("=Data![Other.S2]", "ok"),
        ] {
            assert_eq!(instead(input), written, "{input}");
        }
    }
}
