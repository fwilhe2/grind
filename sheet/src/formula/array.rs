// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Array mode (§3.3 2.2): a `ForceArray` parameter (§6.3.4) such as `SUMPRODUCT`'s, an array
//! formula a document brings (`doc/ods-format.md` §4.4), and an inline array (§5.13), an array
//! even in a plain formula (§4.5 there). Within array mode, §3.3 2.2's rules apply: operators work
//! element by element, a function expecting one value is evaluated per element
//! ([`super::funcs::takes_one_value`]), and a range parameter takes the range whole. A single
//! value or a single row or column is repeated to fit, and a place an array does not reach is
//! `#N/A` (§3.3 2.2.2–2.2.3).

use super::eval::{Address, Engine, Operand, percent, prefix, scalar_binary};
use super::funcs;
use super::lex::Op;
use super::parse::Expr;
use super::value::{FormulaError, Value};

/// A rectangle of values, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Matrix {
    pub rows: usize,
    pub cols: usize,
    cells: Vec<Value>,
}

impl Matrix {
    /// The most elements one result may have: `[.A:.A]*[.1:.1]` must be an error, not an
    /// allocation the size of the grid.
    const MAX_CELLS: usize = 1 << 24;

    /// Has a result of this shape cells, and few enough to make?
    pub(crate) fn fits(rows: usize, cols: usize) -> bool {
        (1..=Self::MAX_CELLS).contains(&rows.saturating_mul(cols))
    }

    /// `cells` row by row, `rows` × `cols` of them.
    pub(crate) fn new(rows: usize, cols: usize, cells: Vec<Value>) -> Self {
        debug_assert_eq!(cells.len(), rows * cols);
        Self { rows, cols, cells }
    }

    pub(crate) fn single(value: Value) -> Self {
        Self {
            rows: 1,
            cols: 1,
            cells: vec![value],
        }
    }

    /// Every element, row by row.
    #[must_use]
    pub fn values(&self) -> &[Value] {
        &self.cells
    }

    /// The element at `row`, `col` of a result this matrix is one argument to (§3.3
    /// 2.2.3): a single row or column stands for every row or column, and a place beyond
    /// it is `#N/A`.
    pub(crate) fn get(&self, row: usize, col: usize) -> Value {
        let row = if self.rows == 1 { 0 } else { row };
        let col = if self.cols == 1 { 0 } else { col };
        if row < self.rows && col < self.cols {
            self.cells[row * self.cols + col].clone()
        } else {
            Value::Error(FormulaError::NA)
        }
    }

    /// One result per place of the largest shape among `matrices` (§3.3 2.2.2), each built
    /// by `f` from the elements every matrix has there.
    fn combine(matrices: &[&Matrix], mut f: impl FnMut(&[Value]) -> Value) -> Self {
        let rows = matrices.iter().map(|m| m.rows).max().unwrap_or(1);
        let cols = matrices.iter().map(|m| m.cols).max().unwrap_or(1);
        if !Self::fits(rows, cols) {
            return Self::single(Value::Error(FormulaError::Value));
        }
        let mut cells = Vec::with_capacity(rows * cols);
        let mut here = Vec::with_capacity(matrices.len());
        for row in 0..rows {
            for col in 0..cols {
                here.clear();
                here.extend(matrices.iter().map(|m| m.get(row, col)));
                cells.push(f(&here));
            }
        }
        Self { rows, cols, cells }
    }
}

/// An inline array's value (§5.13): every element a constant — a number, signed or not, a
/// string, or the bare `TRUE` and `FALSE` LibreOffice writes — or the whole array is `#VALUE!`.
pub(crate) fn inline(rows: &[Vec<Expr>]) -> Result<Matrix, FormulaError> {
    let constant = |element: &Expr| match element {
        Expr::Number(n) => Some(Value::number(*n)),
        Expr::Text(s) => Some(Value::Text(s.clone())),
        Expr::Prefix(op @ (Op::Add | Op::Sub), inner) => match **inner {
            Expr::Number(n) if *op == Op::Sub => Some(Value::number(-n)),
            Expr::Number(n) => Some(Value::number(n)),
            _ => None,
        },
        Expr::Name(name) if name.eq_ignore_ascii_case("TRUE") => Some(Value::Bool(true)),
        Expr::Name(name) if name.eq_ignore_ascii_case("FALSE") => Some(Value::Bool(false)),
        _ => None,
    };
    let cells = rows
        .iter()
        .flatten()
        .map(constant)
        .collect::<Option<Vec<_>>>()
        .ok_or(FormulaError::Value)?;
    Ok(Matrix {
        rows: rows.len(),
        cols: rows[0].len(),
        cells,
    })
}

/// Operands of a plain formula's operator, one of them an array (§5.13): the operator element by
/// element, a range beside the array read as one value as it would be anyway. The oracle never
/// intersects an array, so `SUM({1;2}*{3;4})` is 11 in a plain cell.
pub(super) fn spread(
    engine: &mut Engine,
    operands: Vec<Operand>,
    at: Address,
    f: impl FnMut(&[Value]) -> Value,
) -> Operand {
    let matrices: Vec<Matrix> = operands
        .into_iter()
        .map(|operand| match operand {
            Operand::Array(matrix) => std::rc::Rc::unwrap_or_clone(matrix),
            other => Matrix::single(engine.scalar(other, at)),
        })
        .collect();
    let refs: Vec<&Matrix> = matrices.iter().collect();
    operand(Matrix::combine(&refs, f))
}

/// A call in a plain formula whose one-value argument is an array (§5.13), once per element as in
/// array mode — `SUM(COUNTIF([.A1:.A9];{"a";"b"}))` counts both. `None` when no argument is.
pub(super) fn spread_call(
    engine: &mut Engine,
    name: &str,
    args: &[Expr],
    at: Address,
) -> Option<Operand> {
    if !args.iter().any(yields_array) {
        return None;
    }
    let upper = name.to_uppercase();
    let mut arrays: Vec<(usize, Matrix)> = Vec::new();
    let mut substituted = args.to_vec();
    for (i, arg) in args.iter().enumerate() {
        if yields_array(arg) && funcs::takes_one_value(&upper, i) {
            match engine.operand(arg, at) {
                Operand::Array(matrix) => arrays.push((i, std::rc::Rc::unwrap_or_clone(matrix))),
                other => substituted[i] = literal(&engine.scalar(other, at)),
            }
        }
    }
    if arrays.is_empty() {
        return Some(funcs::call(engine, name, &substituted, at).into());
    }
    let matrices: Vec<&Matrix> = arrays.iter().map(|(_, m)| m).collect();
    Some(operand(Matrix::combine(&matrices, |here| {
        for ((i, _), value) in arrays.iter().zip(here) {
            substituted[*i] = literal(value);
        }
        funcs::call(engine, name, &substituted, at)
    })))
}

/// Whether `expr`, in a plain formula, may come to an array: an inline array, or an operator or a
/// one-value argument over one. Checked before anything is evaluated, so a formula with no inline
/// array pays a walk and no lookup.
fn yields_array(expr: &Expr) -> bool {
    match expr {
        Expr::Array(rows) => rows.len() > 1 || rows[0].len() > 1,
        Expr::Paren(inner) | Expr::Prefix(_, inner) | Expr::Postfix(_, inner) => {
            yields_array(inner)
        }
        Expr::Binary(op, left, right) if !matches!(op, Op::Range | Op::Intersect | Op::Union) => {
            yields_array(left) || yields_array(right)
        }
        Expr::Call { name, args } => {
            let upper = name.to_uppercase();
            args.iter()
                .enumerate()
                .any(|(i, arg)| yields_array(arg) && funcs::takes_one_value(&upper, i))
        }
        _ => false,
    }
}

/// A matrix as an operand: one element is a value.
pub(super) fn operand(matrix: Matrix) -> Operand {
    if matrix.rows == 1 && matrix.cols == 1 {
        matrix.get(0, 0).into()
    } else {
        Operand::Array(std::rc::Rc::new(matrix))
    }
}

/// `expr` evaluated in array mode, as if it sat in cell `at`: the functions it calls take their
/// arguments in array mode too.
pub fn evaluate(engine: &mut Engine, expr: &Expr, at: Address) -> Matrix {
    let array_mode = std::mem::replace(&mut engine.array_mode, true);
    engine.stacked += 1;
    let matrix = evaluated(engine, expr, at);
    engine.stacked -= 1;
    engine.array_mode = array_mode;
    matrix
}

fn evaluated(engine: &mut Engine, expr: &Expr, at: Address) -> Matrix {
    match expr {
        Expr::Paren(inner) => evaluate(engine, inner, at),
        Expr::Prefix(op, inner) => {
            let inner = evaluate(engine, inner, at);
            Matrix::combine(&[&inner], |v| prefix(*op, v[0].clone()))
        }
        Expr::Postfix(_, inner) => {
            let inner = evaluate(engine, inner, at);
            Matrix::combine(&[&inner], |v| percent(v[0].clone()))
        }
        Expr::Binary(op, lhs, rhs) if !matches!(op, Op::Range | Op::Intersect | Op::Union) => {
            let (lhs, rhs) = (evaluate(engine, lhs, at), evaluate(engine, rhs, at));
            Matrix::combine(&[&lhs, &rhs], |v| {
                scalar_binary(*op, v[0].clone(), v[1].clone())
            })
        }
        // A function that returns a reference is the engine's; its cells are the array.
        Expr::Call { name, .. }
            if name.eq_ignore_ascii_case("OFFSET") || name.eq_ignore_ascii_case("INDIRECT") =>
        {
            of_operand(engine, expr, at)
        }
        Expr::Call { name, args } => funcs::call_array(engine, name, args, at)
            .unwrap_or_else(|| call(engine, name, args, at)),
        _ => of_operand(engine, expr, at),
    }
}

/// `expr` as the engine evaluates it, a reference read as the matrix of its cells.
fn of_operand(engine: &mut Engine, expr: &Expr, at: Address) -> Matrix {
    match engine.operand(expr, at) {
        Operand::Value(value) => Matrix::single(value),
        Operand::Area(area) => {
            let (rows, cols) = (area.rows.len(), area.cols.len());
            let cells = engine.values_in(&area);
            Matrix { rows, cols, cells }
        }
        // A cuboid or a list has no rows and columns of its own: the oracle refuses one here.
        Operand::Cuboid(_) | Operand::List(_) => Matrix::single(Value::Error(FormulaError::Value)),
        Operand::Array(matrix) => std::rc::Rc::unwrap_or_clone(matrix),
    }
}

/// A call inside an array: once, when every argument that takes one value got one, and
/// otherwise once per element, each array argument replaced by its element there (§3.3
/// 2.2.3).
fn call(engine: &mut Engine, name: &str, args: &[Expr], at: Address) -> Matrix {
    let upper = name.to_uppercase();
    if upper == "INDEX" {
        return index(engine, args, at);
    }
    let mut arrays: Vec<(usize, Matrix)> = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        if funcs::takes_one_value(&upper, i) && !matches!(arg, Expr::Empty) {
            let matrix = evaluate(engine, arg, at);
            if matrix.values().len() != 1 {
                arrays.push((i, matrix));
            }
        }
    }
    if arrays.is_empty() {
        return Matrix::single(funcs::call(engine, name, args, at));
    }
    let matrices: Vec<&Matrix> = arrays.iter().map(|(_, m)| m).collect();
    let mut substituted = args.to_vec();
    // `IF` with no else, its condition false: an element every sequence skips, where a logical
    // value in an array counts (`doc/ods-format.md` §4.4) — `MIN(IF(…;[.B1:.B4]))` is the oracle's.
    let no_else = upper == "IF" && args.len() == 2;
    Matrix::combine(&matrices, |here| {
        for ((i, _), value) in arrays.iter().zip(here) {
            substituted[*i] = literal(value);
        }
        if no_else && engine.value_of(&substituted[0], at).to_logical() == Ok(false) {
            return Value::Empty;
        }
        funcs::call(engine, name, &substituted, at)
    })
}

/// §6.14.6 `INDEX` inside an array: its `DataSource` evaluated as one, so an expression is as good
/// as a reference, and a zero (or omitted) row or column takes the whole of it — the column
/// `MATCH` searches in `MATCH(TRUE();INDEX([.B1:.B9]>15;0);0)`.
pub(super) fn index(engine: &mut Engine, args: &[Expr], at: Address) -> Matrix {
    let single = |value| Matrix::single(Value::Error(value));
    if args.is_empty() || args.len() > 4 {
        return single(FormulaError::Value);
    }
    let mut number = |i: usize| -> Result<i64, FormulaError> {
        match args.get(i) {
            None | Some(Expr::Empty) => Ok(0),
            Some(arg) => {
                let matrix = evaluate(engine, arg, at);
                Ok(matrix.get(0, 0).to_number()?.trunc() as i64)
            }
        }
    };
    let picked = (|| {
        let (row, col, area) = (number(1)?, number(2)?, number(3)?);
        if row < 0 || col < 0 {
            return Err(FormulaError::Value);
        }
        if area > 1 {
            return Err(FormulaError::Ref);
        }
        Ok((row, col))
    })();
    let (row, col) = match picked {
        Ok(picked) => picked,
        Err(error) => return single(error),
    };
    let source = evaluate(engine, &args[0], at);
    let (row, col) = if args.len() == 2 && source.rows == 1 {
        (0, row)
    } else {
        (row, col)
    };
    let axis = |index: i64, len: usize| -> Result<std::ops::Range<usize>, FormulaError> {
        match index {
            0 => Ok(0..len),
            i if i as usize <= len => Ok(i as usize - 1..i as usize),
            _ => Err(FormulaError::Ref),
        }
    };
    let (rows, cols) = match (axis(row, source.rows), axis(col, source.cols)) {
        (Ok(rows), Ok(cols)) => (rows, cols),
        (Err(error), _) | (_, Err(error)) => return single(error),
    };
    let cells = rows
        .clone()
        .flat_map(|r| cols.clone().map(move |c| (r, c)))
        .map(|(r, c)| source.get(r, c))
        .collect();
    Matrix {
        rows: rows.len(),
        cols: cols.len(),
        cells,
    }
}

/// Whether `expr` computes something in array mode rather than naming cells: a function's
/// argument that does is the array it comes to (§3.3 2.2), one that names cells stays a reference.
pub(crate) fn computes(expr: &Expr) -> bool {
    match expr {
        Expr::Paren(inner) => computes(inner),
        Expr::Prefix(..) | Expr::Postfix(..) => true,
        Expr::Binary(op, ..) => !matches!(op, Op::Range | Op::Intersect | Op::Union),
        Expr::Call { name, .. } => !["INDEX", "OFFSET", "INDIRECT"]
            .iter()
            .any(|f| name.eq_ignore_ascii_case(f)),
        _ => false,
    }
}

/// A value as the expression that evaluates to it, so an element can stand in for the
/// argument it came from. An empty cell becomes an empty parameter, which every function
/// here reads as the empty cell it was — `IF`'s branch is 0, a number is 0.
fn literal(value: &Value) -> Expr {
    match value {
        Value::Empty => Expr::Empty,
        Value::Number(n) => Expr::Number(*n),
        Value::Text(s) => Expr::Text(s.clone()),
        Value::Error(e) => Expr::Error(*e),
        Value::Bool(b) => Expr::Call {
            name: if *b { "TRUE" } else { "FALSE" }.into(),
            args: Vec::new(),
        },
    }
}

/// Whether `expr`, entered as an array formula over one cell, means what it means entered
/// plainly. Array mode iterates a range that stands where one value belongs — an operator's
/// operand, a one-value parameter's argument, the whole formula — and a plain formula meets it at
/// one cell; anywhere else a range is taken whole either way, and inside a `ForceArray` argument
/// both readings are array mode already. A name, a function the catalog does not know and an
/// `INDEX` with a zero row or column may be ranges, so they count as ranges.
#[must_use]
pub fn one_cell_array_is_plain(expr: &Expr) -> bool {
    !ranged(expr) && plain_inside(expr)
}

/// Whether nothing below `expr` puts a range where one value belongs.
fn plain_inside(expr: &Expr) -> bool {
    match expr {
        Expr::Binary(Op::Range | Op::Union | Op::Intersect, left, right) => {
            plain_inside(left) && plain_inside(right)
        }
        Expr::Binary(_, left, right) => {
            one_cell_array_is_plain(left) && one_cell_array_is_plain(right)
        }
        Expr::Prefix(_, inner) | Expr::Postfix(_, inner) => one_cell_array_is_plain(inner),
        Expr::Paren(inner) => plain_inside(inner),
        Expr::Call { name, args } => {
            let name = name.to_uppercase();
            let Some(info) = funcs::catalog().iter().find(|info| info.name == name) else {
                return !args.iter().any(ranged) && args.iter().all(plain_inside);
            };
            let (params, group) = funcs::parameters(info.signature);
            args.iter().enumerate().all(|(i, arg)| {
                let force_array = funcs::parameter_of(i, params.len(), group)
                    .is_some_and(|at| params[at].0 == "ForceArray");
                force_array
                    || if funcs::takes_one_value(&name, i) {
                        one_cell_array_is_plain(arg)
                    } else {
                        plain_inside(arg)
                    }
            })
        }
        Expr::Number(_)
        | Expr::Text(_)
        | Expr::Error(_)
        | Expr::Ref(_)
        | Expr::Name(_)
        | Expr::Empty
        | Expr::Array(_) => true,
    }
}

/// Whether `expr` may stand for more than one cell.
fn ranged(expr: &Expr) -> bool {
    match expr {
        Expr::Ref(reference) => reference.end.is_some(),
        Expr::Array(rows) => rows.len() > 1 || rows[0].len() > 1,
        Expr::Name(_) | Expr::Binary(Op::Range | Op::Union | Op::Intersect, ..) => true,
        Expr::Paren(inner) => ranged(inner),
        Expr::Call { name, args } if name.eq_ignore_ascii_case("INDEX") => args
            .iter()
            .skip(1)
            .take(2)
            .any(|arg| matches!(arg, Expr::Empty | Expr::Number(0.0))),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Matrix, one_cell_array_is_plain};
    use crate::formula::parse::parse;

    fn plain(formula: &str) -> bool {
        one_cell_array_is_plain(&parse(formula).expect("parses"))
    }

    #[test]
    fn a_result_is_at_most_4096_by_4096() {
        assert!(Matrix::fits(4096, 4096));
        assert!(!Matrix::fits(4096, 4097));
        assert!(!Matrix::fits(usize::MAX, 2));
    }

    /// The shapes a spreadsheet service writes as one-cell array formulas, from a Monte Carlo
    /// workbook: every range is taken whole, or sits inside SUMPRODUCT's own array argument.
    #[test]
    fn a_range_taken_whole_reads_the_same_either_way() {
        assert!(plain("=INDEX([.$AL$18:.$AL$78];[.$B$4]+1)"));
        assert!(plain("=INDEX([.$CH$19:.$CH$78];[.$KK19])/12"));
        assert!(plain("=MAX([.$AX$19]:INDEX([.$AX$19:.$AX$78];[.$B$4]))"));
        assert!(plain(
            "=IF([.$C19]=0;0;IFERROR(MAX(0;[.$B$12]*EXP([.$A19])+SUMPRODUCT(([.$A$19:.$A$78]<=[.$A19])*[.$I$19:.$I$78]));0))"
        ));
        // MATCH's search region is ForceArray (§6.14.9): array mode in either reading.
        assert!(plain("=MATCH(TRUE();INDEX([.$Y$19:.$Y$78]>=0.1;0);0)"));
        assert!(plain("=1+2"));
        assert!(plain("=[.A1]*2"));
    }

    /// Where array mode iterates a range and a plain formula meets it at one cell, the two
    /// readings part.
    #[test]
    fn a_range_where_one_value_belongs_reads_differently() {
        // An operator's operand.
        assert!(!plain("=SUM([.A1:.A3]*2)"));
        assert!(!plain("=-[.A1:.A3]"));
        // A one-value parameter's argument, iterated in array mode.
        assert!(!plain("=SUM(LEN([.A1:.A3]))"));
        assert!(!plain("=COUNTIF([.A1:.A9];[.B1:.B3])"));
        // The whole formula: array mode takes its first cell.
        assert!(!plain("=[.A1:.A3]"));
        // INDEX's zero means a whole row or column.
        assert!(!plain("=INDEX([.A1:.B3];0;1)+1"));
        // A name may be a range, and a function this build does not know may take one value.
        assert!(!plain("=Prices*2"));
        assert!(!plain("=NOSUCH([.A1:.A3])"));
        // Parentheses change nothing.
        assert!(!plain("=([.A1:.A3])*2"));
        // Either end of a range may compute, and is looked into.
        assert!(!plain("=SUM([.A1]:OFFSET([.A1];[.B1:.B3];0))"));
        assert!(plain("=SUM([.A1]:OFFSET([.A1];[.B1];0))"));
    }

    #[test]
    fn an_inline_array_of_one_element_is_one_value() {
        assert!(plain("={1}*2"));
        assert!(!plain("={1;2}*2"));
        assert!(!plain("={1|2}*2"));
    }

    /// An argument the function has no parameter for is an error either way.
    #[test]
    fn an_argument_too_many_does_not_decide() {
        assert!(plain("=ABS(1;[.A1:.A3])"));
        assert!(!plain("=ABS([.A1:.A3];1)"));
    }
}
