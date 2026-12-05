// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! §6.14 Lookup Functions — the Small Group's five, and `ADDRESS` from beyond it. `INDEX` returns
//! a reference, so the engine evaluates it (`Engine::index`, and `array.rs` inside an array).
//!
//! `MATCH`, `VLOOKUP` and `HLOOKUP` share one search with three modes:
//!
//! * **exact** (`MatchType` 0, `RangeLookup` FALSE) — the first equal value, unsorted data.
//! * **ascending** (1, TRUE, the default) — the largest value ≤ the key, the last of a run of
//!   equals: `MATCH(2;{1;2;2;3};1)` is 3.
//! * **descending** (-1) — the smallest value ≥ the key, last of a run.
//!
//! A sorted search refuses a cross-type hit (§6.14.9): a Text key landing on a Number is `#N/A`,
//! or every text lookup over a numeric column would succeed on the last row.
//!
//! ponytail: linear search; §6.14.9 permits binary search on sorted data.

use std::cmp::Ordering;
use std::fmt::Write as _;

use crate::model::Pos;

use super::super::array::Matrix;
use super::super::eval::{Address, Area, Operand, order};
use super::super::lex::column_name;
use super::super::value::{FormulaError, Value};
use super::super::wildcard;
use super::Args;

type Answer = Result<Value, FormulaError>;

pub fn call(name: &str, args: &mut Args) -> Option<Answer> {
    Some(match name {
        "CHOOSE" => choose(args),
        "MATCH" => match_(args),
        "LOOKUP" => lookup_vector(args),
        "COM.MICROSOFT.XLOOKUP" => xlookup(args),
        "COM.MICROSOFT.XMATCH" => xmatch(args),
        "VLOOKUP" => lookup(args, true),
        "HLOOKUP" => lookup(args, false),
        "ADDRESS" => address(args),
        _ => return None,
    })
}

/// How a search key is matched against a sorted or unsorted vector.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Exact,
    Ascending,
    Descending,
}

/// The one search behind `MATCH`, `VLOOKUP` and `HLOOKUP`. Returns a 0-based position.
fn search(key: &Value, values: &[Value], mode: Mode) -> Result<usize, FormulaError> {
    let mut found = None;
    for (i, value) in values.iter().enumerate() {
        // An error in the data is not a candidate; propagating it would make one broken
        // cell hide every row below it.
        if value.error().is_some() || *value == Value::Empty {
            continue;
        }
        let Some(ordering) = order(value, key) else {
            continue;
        };
        let candidate = match mode {
            // §6.14.9 and §6.14.12 both defer to HOST-USE-WILDCARDS, and only the unsorted
            // search can honour it — a pattern has no place in an ordering (see `wildcard`).
            Mode::Exact => match (key, value) {
                (Value::Text(pattern), Value::Text(text)) if wildcard::is_pattern(pattern) => {
                    wildcard::matches(pattern, text)
                }
                _ => ordering == Ordering::Equal,
            },
            Mode::Ascending => ordering != Ordering::Greater,
            Mode::Descending => ordering != Ordering::Less,
        };
        if candidate {
            found = Some(i);
            // Exact mode takes the first; the sorted modes take the last of a run.
            if mode == Mode::Exact {
                break;
            }
        }
    }
    let found = found.ok_or(FormulaError::NA)?;
    // §6.14.9: a sorted search that lands on a value of another type is #N/A, not a match.
    if mode != Mode::Exact && order(&values[found], key) != Some(Ordering::Equal) {
        let same_kind = matches!(
            (&values[found], key),
            (Value::Number(_), Value::Number(_))
                | (Value::Text(_), Value::Text(_))
                | (Value::Bool(_), Value::Bool(_))
        );
        if !same_kind {
            return Err(FormulaError::NA);
        }
    }
    Ok(found)
}

/// §6.14.3: an index into the *unevaluated* parameters, so only the chosen one is computed.
fn choose(args: &mut Args) -> Answer {
    args.arity(2..)?;
    let index = args.integer(0)?;
    if index < 1 || index as usize >= args.len() {
        return Err(FormulaError::Value);
    }
    let operand = args.operand(index as usize);
    Ok(args.scalar(operand))
}

/// §6.14.9. `SearchRegion` shall be a vector — a single row or a single column.
fn match_(args: &mut Args) -> Answer {
    args.arity(2..=3)?;
    let key = args.value(0);
    // A ForceArray region (§6.14.9): a reference searched where it is, anything else as the
    // array it evaluates to.
    let values = match args.area(1) {
        Some(area) if area.rows.len() > 1 && area.cols.len() > 1 => {
            return Err(FormulaError::Value);
        }
        Some(area) => args.values_in(&area),
        None if args.layers(1).is_some() => return Err(FormulaError::Value),
        None => {
            let region = args.array(1);
            if region.rows > 1 && region.cols > 1 {
                return Err(FormulaError::Value);
            }
            region.values().to_vec()
        }
    };
    let mode = match if args.len() > 2 && !args.omitted(2) {
        args.integer(2)?
    } else {
        1
    } {
        0 => Mode::Exact,
        1 => Mode::Ascending,
        -1 => Mode::Descending,
        _ => return Err(FormulaError::Value),
    };
    Ok(Value::number(search(&key, &values, mode)? as f64 + 1.0))
}

/// §6.14.8 `LOOKUP(Find; Searched; Results)`: the largest value at or below `Find` in a sorted row
/// or column, the last of a run, and the cell at its position in `Results` — or, without one, in
/// `Searched`'s own last row or column (its first row is searched when it is wider than tall).
fn lookup_vector(args: &mut Args) -> Answer {
    args.arity(2..=3)?;
    let key = args.value(0);
    let (cells_found, rows, cols) = cells(args, 1)?;
    let across = cols > rows;
    let searched: Vec<Value> = if across {
        cells_found[..cols].to_vec()
    } else {
        cells_found.iter().step_by(cols.max(1)).cloned().collect()
    };
    let i = search(&key, &searched, Mode::Ascending)?;
    if args.len() > 2 {
        let (results, _, _) = cells(args, 2)?;
        return results.get(i).cloned().ok_or(FormulaError::NA);
    }
    Ok(if across {
        cells_found[(rows - 1) * cols + i].clone()
    } else {
        cells_found[i * cols + cols - 1].clone()
    })
}

/// The cells of the `i`th argument — a reference where it is, anything else as the array it
/// evaluates to — and how many rows and columns they make. A reference across sheets is no
/// rows and columns to search: `#VALUE!`, as the oracle refuses one.
fn cells(args: &mut Args, i: usize) -> Result<(Vec<Value>, usize, usize), FormulaError> {
    if let Some(area) = args.area(i) {
        let (rows, cols) = (area.rows.len(), area.cols.len());
        Ok((args.values_in(&area), rows, cols))
    } else if args.layers(i).is_some() {
        Err(FormulaError::Value)
    } else {
        let array = args.array(i);
        Ok((array.values().to_vec(), array.rows, array.cols))
    }
}

/// Excel's search behind `XLOOKUP` and `XMATCH`: `match_mode` 0 equal, -1 equal or the next
/// smaller, 1 equal or the next larger, 2 a wildcard pattern; `search_mode` 1 from the first, -1
/// from the last, and 2 and -2 the same over data sorted as they promise. A 0-based position.
fn xsearch(
    key: &Value,
    values: &[Value],
    match_mode: i64,
    search_mode: i64,
) -> Result<usize, FormulaError> {
    if !matches!(match_mode, -1..=2) || !matches!(search_mode, -2 | -1 | 1 | 2) {
        return Err(FormulaError::Value);
    }
    // An empty key is nothing to look for.
    if *key == Value::Empty {
        return Err(FormulaError::NA);
    }
    let visit: Vec<usize> = if search_mode < 0 {
        (0..values.len()).rev().collect()
    } else {
        (0..values.len()).collect()
    };
    let same_kind = |a: &Value, b: &Value| {
        matches!(
            (a, b),
            (Value::Number(_), Value::Number(_))
                | (Value::Text(_), Value::Text(_))
                | (Value::Bool(_), Value::Bool(_))
        )
    };
    let mut best: Option<usize> = None;
    for &i in &visit {
        let value = &values[i];
        if value.error().is_some() || *value == Value::Empty {
            continue;
        }
        let equal = match (match_mode, key, value) {
            (2, Value::Text(pattern), Value::Text(text)) => wildcard::matches(pattern, text),
            _ => order(value, key) == Some(Ordering::Equal),
        };
        if equal {
            return Ok(i);
        }
        if match_mode == 0 || match_mode == 2 || !same_kind(value, key) {
            continue;
        }
        let wanted = if match_mode < 0 {
            Ordering::Less
        } else {
            Ordering::Greater
        };
        if order(value, key) != Some(wanted) {
            continue;
        }
        let closer = best.is_none_or(|b| order(value, &values[b]) == Some(wanted.reverse()));
        if closer {
            best = Some(i);
        }
    }
    best.ok_or(FormulaError::NA)
}

/// An optional integer parameter, `default` when omitted.
fn mode(args: &mut Args, i: usize, default: i64) -> Result<i64, FormulaError> {
    if args.len() > i && !args.omitted(i) {
        args.integer(i)
    } else {
        Ok(default)
    }
}

/// Excel's `XLOOKUP(Key; LookupArray; ReturnArray; IfNotFound; MatchMode; SearchMode)`, one value:
/// the return array's cell beside the key — its first cell across, when it is wider. A return
/// array of another length is `#VALUE!`.
fn xlookup(args: &mut Args) -> Answer {
    args.arity(3..=6)?;
    let key = args.value(0);
    let (match_mode, search_mode) = (mode(args, 4, 0)?, mode(args, 5, 1)?);
    let (values, rows, cols) = cells(args, 1)?;
    if rows > 1 && cols > 1 {
        return Err(FormulaError::Value);
    }
    let (results, result_rows, result_cols) = cells(args, 2)?;
    let down = cols == 1 && rows > 1 || (rows == 1 && cols == 1 && result_cols == 1);
    if (down && result_rows != values.len()) || (!down && result_cols != values.len()) {
        return Err(FormulaError::Value);
    }
    match xsearch(&key, &values, match_mode, search_mode) {
        Ok(i) => Ok(if down {
            results[i * result_cols].clone()
        } else {
            results[i].clone()
        }),
        Err(FormulaError::NA) if args.len() > 3 && !args.omitted(3) => Ok(args.value(3)),
        Err(e) => Err(e),
    }
}

/// Excel's `XMATCH(Key; LookupArray; MatchMode; SearchMode)`: the 1-based position `XLOOKUP`
/// would take its value from.
fn xmatch(args: &mut Args) -> Answer {
    args.arity(2..=4)?;
    let key = args.value(0);
    let (match_mode, search_mode) = (mode(args, 2, 0)?, mode(args, 3, 1)?);
    let (values, rows, cols) = cells(args, 1)?;
    if rows > 1 && cols > 1 {
        return Err(FormulaError::Value);
    }
    Ok(Value::number(
        xsearch(&key, &values, match_mode, search_mode)? as f64 + 1.0,
    ))
}

/// §6.14.12 `VLOOKUP` and §6.14.5 `HLOOKUP`, the same function transposed.
fn lookup(args: &mut Args, vertical: bool) -> Answer {
    args.arity(3..=4)?;
    let key = args.value(0);
    let source = match args.operand(1) {
        Operand::Area(area) => area,
        Operand::Array(table) => return lookup_array(args, &key, &table, vertical),
        Operand::Value(_) | Operand::Cuboid(_) | Operand::List(_) => {
            return Err(FormulaError::Value);
        }
    };
    let offset = args.integer(2)?;
    if offset < 1 {
        return Err(FormulaError::Value);
    }
    // The default is the sorted search, which is the surprising half of both functions.
    let sorted = args.omitted(3) || args.logical(3)?;
    let mode = if sorted { Mode::Ascending } else { Mode::Exact };

    let first = Area {
        sheet: source.sheet,
        rows: if vertical {
            source.rows.clone()
        } else {
            source.rows.start..source.rows.start + 1
        },
        cols: if vertical {
            source.cols.start..source.cols.start + 1
        } else {
            source.cols.clone()
        },
    };
    let values = args.values_in(&first);
    let hit = search(&key, &values, mode)? as u32;

    let offset = offset as u32 - 1;
    let (row, col) = if vertical {
        (source.rows.start + hit, source.cols.start + offset)
    } else {
        (source.rows.start + offset, source.cols.start + hit)
    };
    if !source.rows.contains(&row) || !source.cols.contains(&col) {
        return Err(FormulaError::Ref);
    }
    Ok(args.value_at(Address::new(source.sheet, Pos::new(row, col))))
}

/// `VLOOKUP` and `HLOOKUP` over an inline array (§5.13), searched as a range would be.
fn lookup_array(args: &mut Args, key: &Value, table: &Matrix, vertical: bool) -> Answer {
    let offset = args.integer(2)?;
    if offset < 1 {
        return Err(FormulaError::Value);
    }
    let sorted = args.omitted(3) || args.logical(3)?;
    let mode = if sorted { Mode::Ascending } else { Mode::Exact };
    let (along, across) = if vertical {
        (table.rows, table.cols)
    } else {
        (table.cols, table.rows)
    };
    let at = |i: usize, j: usize| {
        if vertical {
            table.get(i, j)
        } else {
            table.get(j, i)
        }
    };
    let first: Vec<Value> = (0..along).map(|i| at(i, 0)).collect();
    let hit = search(key, &first, mode)?;
    let offset = offset as usize - 1;
    if offset >= across {
        return Err(FormulaError::Ref);
    }
    Ok(at(hit, offset))
}

/// §6.14.2 `ADDRESS( Row ; Column [ ; Abs = 1 [ ; A1Style = TRUE [ ; Sheet ] ] ] )`: a reference
/// spelled as text — `$C$2`, `R2C[3]`, `Data.$C$2`. `Abs` follows Table 21, with 5 to 8 read as 1
/// to 4 as the oracle does. A sheet name is separated by `.` (A1) or `!` (R1C1) and quoted unless
/// it is letters, digits and `_` not starting with a digit — the oracle's rule, measured
/// (`doc/ods-format.md` §4.1).
fn address(args: &mut Args) -> Answer {
    args.arity(2..=5)?;
    if args.omitted(0) || args.omitted(1) {
        return Err(FormulaError::Value);
    }
    let (row, col) = (args.integer(0)?, args.integer(1)?);
    if !(1..=i64::from(crate::MAX_ROWS)).contains(&row)
        || !(1..=i64::from(crate::MAX_COLS)).contains(&col)
    {
        return Err(FormulaError::Value);
    }
    let abs = if args.len() > 2 && !args.omitted(2) {
        args.integer(2)?
    } else {
        1
    };
    let (row_absolute, col_absolute) = match abs {
        1 | 5 => (true, true),
        2 | 6 => (true, false),
        3 | 7 => (false, true),
        4 | 8 => (false, false),
        _ => return Err(FormulaError::Value),
    };
    let a1 = args.len() <= 3 || args.omitted(3) || args.logical(3)?;
    let sheet = if args.len() > 4 && !args.omitted(4) {
        args.text(4)?
    } else {
        String::new()
    };

    let mut out = String::new();
    if !sheet.is_empty() {
        let plain = sheet.chars().all(|c| c.is_alphanumeric() || c == '_')
            && !sheet.starts_with(|c: char| c.is_ascii_digit());
        if plain {
            out.push_str(&sheet);
        } else {
            let _ = write!(out, "'{}'", sheet.replace('\'', "''"));
        }
        out.push(if a1 { '.' } else { '!' });
    }
    let dollar = |absolute: bool| if absolute { "$" } else { "" };
    if a1 {
        let _ = write!(
            out,
            "{}{}{}{row}",
            dollar(col_absolute),
            column_name(col as u32 - 1),
            dollar(row_absolute)
        );
    } else {
        let part = |axis: char, n: i64, absolute: bool| {
            if absolute {
                format!("{axis}{n}")
            } else {
                format!("{axis}[{n}]")
            }
        };
        out.push_str(&part('R', row, row_absolute));
        out.push_str(&part('C', col, col_absolute));
    }
    Ok(Value::Text(out))
}

#[cfg(test)]
mod tests {
    use super::super::super::eval::{Address, Engine};
    use super::super::super::value::{FormulaError, Value};
    use crate::model::{CellValue, Document, Pos, Sheet};

    /// A lookup table: A1:B5 is 1/"one", 2/"two", 2/"TWO", 5/"five", "apple"/"fruit".
    fn document() -> Document {
        let mut sheet = Sheet::new("Sheet1");
        for (row, key, label) in [
            (0, CellValue::Number(1.0), "one"),
            (1, CellValue::Number(2.0), "two"),
            (2, CellValue::Number(2.0), "TWO"),
            (3, CellValue::Number(5.0), "five"),
            (4, CellValue::Text("apple".into()), "fruit"),
        ] {
            sheet.set(Pos::new(row, 0), key);
            sheet.set(Pos::new(row, 1), CellValue::Text(label.into()));
        }
        Document {
            sheets: vec![sheet],
            ..Default::default()
        }
    }

    fn eval(formula: &str) -> Value {
        let document = document();
        Engine::new(&document).eval(formula, Address::new(0, Pos::new(20, 20)))
    }

    #[test]
    fn a_sorted_search_takes_the_last_of_a_run_and_the_largest_below() {
        // §6.14.9's rule, and the one everybody remembers backwards.
        assert_eq!(eval("=MATCH(2;[.A1:.A4];1)"), Value::Number(3.0));
        assert_eq!(eval("=MATCH(4;[.A1:.A4];1)"), Value::Number(3.0)); // largest ≤ 4
        assert_eq!(
            eval("=MATCH(0;[.A1:.A4];1)"),
            Value::Error(FormulaError::NA)
        );
        assert_eq!(eval("=MATCH(2;[.A1:.A4];0)"), Value::Number(2.0)); // exact: the first
    }

    #[test]
    fn a_sorted_search_across_types_is_na_rather_than_the_last_row() {
        // Without §6.14.9's type check this finds row 4, since every number sorts below
        // every text (§6.4.9) — a confidently wrong answer.
        assert_eq!(
            eval("=MATCH(\"zebra\";[.A1:.A4];1)"),
            Value::Error(FormulaError::NA)
        );
    }

    #[test]
    fn vlookup_defaults_to_the_sorted_search() {
        assert_eq!(eval("=VLOOKUP(2;[.A1:.B4];2)"), Value::Text("TWO".into()));
        assert_eq!(
            eval("=VLOOKUP(2;[.A1:.B4];2;FALSE())"),
            Value::Text("two".into())
        );
        assert_eq!(
            eval("=VLOOKUP(3;[.A1:.B4];2;FALSE())"),
            Value::Error(FormulaError::NA)
        );
        assert_eq!(
            eval("=VLOOKUP(2;[.A1:.B4];3)"),
            Value::Error(FormulaError::Ref)
        );
    }

    #[test]
    fn hlookup_is_vlookup_transposed() {
        // Read across instead of down: row 1 of A1:B2 is 1 and "one", so searching it for
        // 1 hits column A, and row 2 of that column is the number 2.
        assert_eq!(eval("=HLOOKUP(1;[.A1:.B2];2;FALSE())"), Value::Number(2.0));
        assert_eq!(
            eval("=HLOOKUP(\"one\";[.A1:.B2];2;FALSE())"),
            Value::Text("two".into())
        );
    }

    #[test]
    fn index_and_choose_pick_by_position() {
        assert_eq!(eval("=INDEX([.A1:.B4];2;2)"), Value::Text("two".into()));
        assert_eq!(eval("=INDEX([.B1:.B4];3)"), Value::Text("TWO".into())); // one column
        assert_eq!(
            eval("=INDEX([.A1:.B4];9;1)"),
            Value::Error(FormulaError::Ref)
        );
        assert_eq!(
            eval("=CHOOSE(2;\"a\";\"b\";\"c\")"),
            Value::Text("b".into())
        );
        // §6.14.3: only the chosen parameter is evaluated, so the division never happens.
        assert_eq!(eval("=CHOOSE(1;\"a\";1/0)"), Value::Text("a".into()));
        assert_eq!(eval("=CHOOSE(4;\"a\")"), Value::Error(FormulaError::Value));
    }

    #[test]
    fn an_unsorted_search_and_a_criterion_both_read_text_as_a_pattern() {
        // §3.4 item 6, and only where the host properties reach: the exact searches and
        // `=`/`<>`. B5 is "fruit", A5 is "apple".
        assert_eq!(eval("=MATCH(\"ap*\";[.A1:.A5];0)"), Value::Number(5.0));
        assert_eq!(eval("=MATCH(\"?pple\";[.A1:.A5];0)"), Value::Number(5.0));
        assert_eq!(
            eval("=MATCH(\"pple\";[.A1:.A5];0)"),
            Value::Error(FormulaError::NA) // anchored: no implicit leading `*`
        );
        assert_eq!(
            eval("=VLOOKUP(\"a*\";[.A1:.B5];2;FALSE())"),
            Value::Text("fruit".into())
        );
        assert_eq!(eval("=COUNTIF([.B1:.B5];\"t*\")"), Value::Number(2.0));
        assert_eq!(eval("=COUNTIF([.B1:.B5];\"<>t*\")"), Value::Number(3.0));
        assert_eq!(eval("=COUNTIF([.B1:.B5];\"~*\")"), Value::Number(0.0));
    }

    #[test]
    fn the_conditional_functions_count_sum_and_average_what_matches() {
        assert_eq!(eval("=COUNTIF([.A1:.A5];2)"), Value::Number(2.0));
        assert_eq!(eval("=COUNTIF([.A1:.A5];\">1\")"), Value::Number(3.0));
        assert_eq!(eval("=SUMIF([.A1:.A5];\">1\")"), Value::Number(9.0));
        // §6.16.62: the third range is taken by geometry from its top-left corner.
        assert_eq!(eval("=SUMIF([.A1:.A3];2;[.A2])"), Value::Number(7.0));
        assert_eq!(eval("=AVERAGEIF([.A1:.A5];\">1\")"), Value::Number(3.0));
    }
}
