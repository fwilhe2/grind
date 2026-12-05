// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! §6.5 Matrix Functions, and §6.18.29 `FREQUENCY`: the functions that return an array. Measured
//! against LibreOffice in `doc/ods-format.md` §4.6. An element that is not a number — text, an
//! empty cell — makes a matrix function `#VALUE!`; a logical value is the number it is.

use super::super::array::Matrix;
use super::super::value::{FormulaError, Value};
use super::Args;

type Answer = Result<Value, FormulaError>;

/// The functions whose answer is an array.
pub(super) const ARRAYS: [&str; 5] = ["FREQUENCY", "MINVERSE", "MMULT", "MUNIT", "TRANSPOSE"];

/// MDETERM, and an array function where one value is wanted: its top-left element.
pub fn call(name: &str, args: &mut Args) -> Option<Answer> {
    if name == "MDETERM" {
        return Some(mdeterm(args));
    }
    let matrix = array(name, args)?;
    Some(matrix.map(|matrix| matrix.get(0, 0)))
}

/// The array an array function returns, or `None` for any other name.
pub(super) fn array(name: &str, args: &mut Args) -> Option<Result<Matrix, FormulaError>> {
    Some(match name {
        "MMULT" => mmult(args),
        "MINVERSE" => minverse(args),
        "MUNIT" => munit(args),
        "TRANSPOSE" => transpose(args),
        "FREQUENCY" => frequency(args),
        _ => return None,
    })
}

/// A rectangle of numbers, row by row.
struct Numbers {
    rows: usize,
    cols: usize,
    cells: Vec<f64>,
}

impl Numbers {
    /// The `i`th argument evaluated as an array, every element a number.
    fn of(args: &mut Args, i: usize) -> Result<Self, FormulaError> {
        let matrix = args.array(i);
        let cells = matrix
            .values()
            .iter()
            .map(|value| match value {
                Value::Number(n) => Ok(*n),
                Value::Bool(b) => Ok(f64::from(u8::from(*b))),
                Value::Error(e) => Err(*e),
                Value::Empty | Value::Text(_) => Err(FormulaError::Value),
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            rows: matrix.rows,
            cols: matrix.cols,
            cells,
        })
    }

    fn square(args: &mut Args, i: usize) -> Result<Self, FormulaError> {
        let numbers = Self::of(args, i)?;
        if numbers.rows == numbers.cols {
            Ok(numbers)
        } else {
            Err(FormulaError::Value)
        }
    }

    fn into_matrix(self) -> Matrix {
        let cells = self.cells.into_iter().map(Value::number).collect();
        Matrix::new(self.rows, self.cols, cells)
    }
}

/// §6.5.4: the matrix product; `COLUMNS(A) = ROWS(B)` or `#VALUE!`.
fn mmult(args: &mut Args) -> Result<Matrix, FormulaError> {
    args.arity(2..=2)?;
    let (a, b) = (Numbers::of(args, 0)?, Numbers::of(args, 1)?);
    if a.cols != b.rows {
        return Err(FormulaError::Value);
    }
    let (rows, cols) = (a.rows, b.cols);
    let mut cells = Vec::with_capacity(rows * cols);
    for m in 0..rows {
        for n in 0..cols {
            cells.push(
                (0..a.cols)
                    .map(|k| a.cells[m * a.cols + k] * b.cells[k * cols + n])
                    .sum(),
            );
        }
    }
    Ok(Numbers { rows, cols, cells }.into_matrix())
}

/// §6.5.6: rows and columns exchanged, each element as it is — an empty cell stays empty.
fn transpose(args: &mut Args) -> Result<Matrix, FormulaError> {
    args.arity(1..=1)?;
    let source = args.array(0);
    let cells = (0..source.cols)
        .flat_map(|c| (0..source.rows).map(move |r| (r, c)))
        .map(|(r, c)| source.get(r, c))
        .collect();
    Ok(Matrix::new(source.cols, source.rows, cells))
}

/// §6.5.5: the unit matrix of `N` rows; `N` below 1 is `#VALUE!`, as Excel has it.
fn munit(args: &mut Args) -> Result<Matrix, FormulaError> {
    args.arity(1..=1)?;
    let n = usize::try_from(args.integer(0)?).map_err(|_| FormulaError::Value)?;
    if n == 0 || n.saturating_mul(n) > Matrix::MAX_CELLS {
        return Err(FormulaError::Value);
    }
    let cells = (0..n * n)
        .map(|i| f64::from(u8::from(i / n == i % n)))
        .collect();
    Ok(Numbers {
        rows: n,
        cols: n,
        cells,
    }
    .into_matrix())
}

/// The LU decomposition of a square matrix by Gaussian elimination with partial pivoting, in
/// place: `None` when a pivot is exactly zero. The sign is the permutation's.
fn decompose(a: &mut Numbers) -> Option<(Vec<usize>, f64)> {
    let n = a.rows;
    let mut order: Vec<usize> = (0..n).collect();
    let mut sign = 1.0;
    for k in 0..n {
        let pivot = (k..n).max_by(|&i, &j| {
            a.cells[i * n + k]
                .abs()
                .total_cmp(&a.cells[j * n + k].abs())
        })?;
        if a.cells[pivot * n + k] == 0.0 {
            return None;
        }
        if pivot != k {
            for c in 0..n {
                a.cells.swap(k * n + c, pivot * n + c);
            }
            order.swap(k, pivot);
            sign = -sign;
        }
        for r in k + 1..n {
            let factor = a.cells[r * n + k] / a.cells[k * n + k];
            a.cells[r * n + k] = factor;
            for c in k + 1..n {
                a.cells[r * n + c] -= factor * a.cells[k * n + c];
            }
        }
    }
    Some((order, sign))
}

/// §6.5.2: the determinant, 0 for a singular matrix; a matrix that is not square is `#VALUE!`.
fn mdeterm(args: &mut Args) -> Answer {
    args.arity(1..=1)?;
    let mut a = Numbers::square(args, 0)?;
    let n = a.rows;
    Ok(Value::number(match decompose(&mut a) {
        Some((_, sign)) => (0..n).fold(sign, |det, k| det * a.cells[k * n + k]),
        None => 0.0,
    }))
}

/// §6.5.3: the inverse; a singular matrix "should return an Error value", `#NUM!` here as in
/// Excel, and one that is not square `#VALUE!`.
fn minverse(args: &mut Args) -> Result<Matrix, FormulaError> {
    args.arity(1..=1)?;
    let mut a = Numbers::square(args, 0)?;
    let n = a.rows;
    let (order, _) = decompose(&mut a).ok_or(FormulaError::Num)?;
    let mut cells = vec![0.0; n * n];
    // Each column of the inverse solves L·U·x = the permuted unit column.
    for col in 0..n {
        let mut x: Vec<f64> = order
            .iter()
            .map(|&row| f64::from(u8::from(row == col)))
            .collect();
        for r in 0..n {
            for c in 0..r {
                x[r] -= a.cells[r * n + c] * x[c];
            }
        }
        for r in (0..n).rev() {
            for c in r + 1..n {
                x[r] -= a.cells[r * n + c] * x[c];
            }
            x[r] /= a.cells[r * n + r];
        }
        for (r, value) in x.into_iter().enumerate() {
            cells[r * n + col] = value;
        }
    }
    Ok(Numbers {
        rows: n,
        cols: n,
        cells,
    }
    .into_matrix())
}

/// §6.18.29: a column with one count per bin and one for everything above the last. Each value
/// counts in the smallest bin at or above it, the first of equal bins, and the counts stand in the
/// bins' own order. With no bins every value is counted once (the oracle says `#VALUE!`; the spec
/// wins), and with no data every count is 0. Bins of any shape are read row by row, as the oracle
/// reads them.
fn frequency(args: &mut Args) -> Result<Matrix, FormulaError> {
    args.arity(2..=2)?;
    let data = args.numbers_range(0..1)?;
    let bins = args.numbers_range(1..2)?;
    let mut sorted: Vec<usize> = (0..bins.len()).collect();
    sorted.sort_by(|&a, &b| bins[a].total_cmp(&bins[b]));
    let mut counts = vec![0.0; bins.len() + 1];
    for x in data {
        let at = sorted.partition_point(|&bin| bins[bin] < x);
        counts[sorted.get(at).copied().unwrap_or(bins.len())] += 1.0;
    }
    Ok(Numbers {
        rows: counts.len(),
        cols: 1,
        cells: counts,
    }
    .into_matrix())
}
