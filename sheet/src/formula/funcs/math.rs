// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! §6.16 Mathematical Functions and §6.17 Rounding Functions — the Small Group's 24 and 3, and
//! `QUOTIENT`, `SIGN`, `SUBTOTAL`, `SUMPRODUCT`, `ROUNDUP`, `ROUNDDOWN`, `MROUND`, `CEILING` and
//! `FLOOR` from beyond it, with Excel's `CEILING` and `FLOOR` under LibreOffice's names for them.
//!
//! Domain errors mostly need no code: a non-finite result becomes `#NUM!` in [`Value::number`].
//! Only where IEEE 754 disagrees with §6 — a division that must be `#DIV/0!` — is it written out.

use super::super::eval::Skip;
use super::super::value::{FormulaError, Value, nearly, sum};
use super::Args;

type Answer = Result<Value, FormulaError>;

pub(super) fn call(name: &str, args: &mut Args) -> Option<Answer> {
    Some(match name {
        // One number in, one number out — §6.16.2 through §6.16.69.
        "ABS" => unary(args, f64::abs),
        "ACOS" => unary(args, f64::acos),
        "ASIN" => unary(args, f64::asin),
        "ATAN" => unary(args, f64::atan),
        "COS" => unary(args, f64::cos),
        "SIN" => unary(args, f64::sin),
        "TAN" => unary(args, f64::tan),
        "EXP" => unary(args, f64::exp),
        "LN" => unary(args, f64::ln),
        "LOG10" => unary(args, f64::log10),
        "SQRT" => unary(args, f64::sqrt),
        "DEGREES" => unary(args, f64::to_degrees),
        "RADIANS" => unary(args, f64::to_radians),
        // §6.17.2: rounding towards negative infinity, which is floor and not truncation —
        // of the value as it is shown, as every step to a whole number here is.
        "INT" => unary(args, |n| shown(n).floor()),
        "EVEN" => unary(args, |n| step_away(n, 2.0, 0.0)),
        "ODD" => unary(args, |n| step_away(n, 2.0, 1.0)),

        "PI" => nullary(args, std::f64::consts::PI),
        "RAND" => nullary(args, random()),
        "RANDBETWEEN" => random_between(args),
        "ATAN2" => atan2(args),
        "POWER" => power(args),
        "MOD" => modulo(args),
        "LOG" => log(args),
        "FACT" => fact(args),
        "SUM" => sequence(args, |ns| sum(ns.iter().copied())),
        "SUMIF" => super::criterion::conditional(args, super::criterion::Mode::Sum),
        "SUMIFS" => super::criterion::several(args, super::criterion::Mode::Sum),
        "PRODUCT" => sequence(args, product),
        "SUBTOTAL" => subtotal(args),
        "COM.MICROSOFT.AGGREGATE" => aggregate(args),
        "SUMPRODUCT" => sumproduct(args),
        "ROUND" => scaled(args, |x| shown(x).round()),
        "TRUNC" => scaled(args, |x| shown(x).trunc()),
        "ROUNDUP" => scaled(args, |x| shown(x).abs().ceil().copysign(x)),
        "ROUNDDOWN" => scaled(args, |x| shown(x).trunc()),
        "MROUND" => mround(args),
        "CEILING" => multiple(args, f64::ceil),
        "FLOOR" => multiple(args, f64::floor),
        "COM.MICROSOFT.CEILING" => excel_multiple(args, f64::ceil, None),
        "COM.MICROSOFT.FLOOR" => excel_multiple(args, f64::floor, Some(FormulaError::DivZero)),
        "COM.MICROSOFT.CEILING.PRECISE" | "COM.MICROSOFT.ISO.CEILING" => {
            precise_multiple(args, f64::ceil, 2)
        }
        "COM.MICROSOFT.FLOOR.PRECISE" => precise_multiple(args, f64::floor, 2),
        "COM.MICROSOFT.CEILING.MATH" => math_multiple(args, f64::ceil, f64::floor),
        "COM.MICROSOFT.FLOOR.MATH" => math_multiple(args, f64::floor, f64::ceil),
        "QUOTIENT" => quotient(args),
        "SIGN" => unary(args, |n| if n == 0.0 { 0.0 } else { n.signum() }),
        "COMBIN" => choose(args, true),
        "PERMUT" => choose(args, false),
        _ => return None,
    })
}

/// §6.16.16 `COMBIN( N ; R )` and §6.18.59 `PERMUT( N ; K )`, both truncated: the ways to pick `R`
/// of `N`, as sets or in order. `R > N` or a negative is `#NUM!`.
fn choose(args: &mut Args, sets: bool) -> Answer {
    args.arity(2..=2)?;
    let (n, r) = (args.number(0)?.trunc(), args.number(1)?.trunc());
    if !(0.0..=n).contains(&r) {
        return Err(FormulaError::Num);
    }
    let r = if sets { r.min(n - r) } else { r };
    let mut result = 1.0;
    for i in 0..r as u64 {
        result *= n - i as f64;
        if sets {
            result /= i as f64 + 1.0;
        }
        if result == f64::INFINITY {
            break;
        }
    }
    Ok(Value::number(result.round()))
}

/// §6.16.47 `PRODUCT`, and 0 for no numbers at all, as the oracle and Excel answer
/// (`doc/ods-format.md` §4.1) rather than the empty product's 1.
pub(super) fn product(numbers: &[f64]) -> f64 {
    if numbers.is_empty() {
        0.0
    } else {
        numbers.iter().product()
    }
}

fn sequence(args: &mut Args, f: impl Fn(&[f64]) -> f64) -> Answer {
    Ok(Value::number(f(&args.numbers()?)))
}

fn unary(args: &mut Args, f: impl Fn(f64) -> f64) -> Answer {
    args.arity(1..=1)?;
    Ok(Value::number(f(args.number(0)?)))
}

/// §6.16.50: a number from 0 up to but not including 1. `std`'s hasher is keyed afresh from the
/// operating system's randomness for every thread and stepped on for every hasher, which is
/// unpredictable enough for a spreadsheet's dice.
fn random() -> f64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(0);
    (hasher.finish() >> 11) as f64 / (1u64 << 53) as f64
}

/// §6.16.51 `RANDBETWEEN( A ; B )`: a whole number from `A` to `B`, both included and both
/// converted as §6.3.6 converts an Integer. `A > B` is `#NUM!`.
fn random_between(args: &mut Args) -> Answer {
    args.arity(2..=2)?;
    let (a, b) = (args.integer(0)?, args.integer(1)?);
    if a > b {
        return Err(FormulaError::Num);
    }
    let span = (b - a + 1) as f64;
    Ok(Value::number(
        (a as f64 + (random() * span).floor()).min(b as f64),
    ))
}

fn nullary(args: &Args, value: f64) -> Answer {
    args.arity(0..=0)?;
    Ok(Value::Number(value))
}

/// §6.16.60 `SUBTOTAL( Function ; Sequence … )`: one of eleven aggregates over the referenced
/// cells that are not hidden by the filter (nor, for 101 to 111, by hand) and hold no subtotal of
/// their own ([`Args::counted`]).
///
/// Several references are accepted, as Excel and the oracle do. The function number is truncated;
/// one outside both bands, an empty one, or a non-reference sequence is `#VALUE!` where the oracle
/// answers `Err:502` (`doc/ods-format.md` §4.1).
fn subtotal(args: &mut Args) -> Answer {
    args.arity(2..)?;
    if args.omitted(0) {
        return Err(FormulaError::Value);
    }
    let (function, collapsed) = match args.integer(0)? {
        id @ 1..=11 => (id, false),
        id @ 101..=111 => (id - 100, true),
        _ => return Err(FormulaError::Value),
    };
    let skip = Skip {
        filtered: true,
        by_hand: collapsed,
        nested: true,
    };
    let mut values = Vec::new();
    for i in 1..args.len() {
        values.extend(args.counted(i, skip).ok_or(FormulaError::Value)?);
    }
    let count = |keep: fn(&Value) -> bool| {
        Ok(Value::number(
            values.iter().filter(|v| keep(v)).count() as f64
        ))
    };
    match function {
        2 => return count(|v| matches!(v, Value::Number(_))),
        3 => return count(|v| !matches!(v, Value::Empty)),
        _ => {}
    }
    let mut numbers = Vec::new();
    for value in &values {
        match value {
            Value::Number(n) => numbers.push(*n),
            Value::Error(e) => return Err(*e),
            Value::Empty | Value::Text(_) | Value::Bool(_) => {}
        }
    }
    use super::stat::{extreme_of, mean, moment_of};
    match function {
        1 => mean(&numbers),
        4 => extreme_of(&numbers, true),
        5 => extreme_of(&numbers, false),
        6 => Ok(Value::number(product(&numbers))),
        7 => moment_of(&numbers, true, true),
        8 => moment_of(&numbers, false, true),
        9 => Ok(Value::number(sum(numbers.iter().copied()))),
        10 => moment_of(&numbers, true, false),
        _ => moment_of(&numbers, false, false),
    }
}

/// Excel's `AGGREGATE( Function ; Options ; R… )`, under the oracle's name for it
/// (`doc/ods-format.md` §4.1): `SUBTOTAL` with nineteen functions and a say in what it skips.
/// Bit 1 of `Options` skips hidden rows, filtered or by hand; bit 2 skips errors; 0 to 3 skip other
/// subtotals. Functions 14 to 19 take one array and a `k` after it.
fn aggregate(args: &mut Args) -> Answer {
    use super::stat::{
        exclusive, extreme_of, mean, median_of, mode_of, moment_of, nth_of, percentile_of,
        quartile_exc_of, quartile_of, ranked,
    };
    args.arity(3..)?;
    let function = args.integer(0).map_err(|_| FormulaError::Value)?;
    let option = if args.omitted(1) {
        0
    } else {
        args.integer(1).map_err(|_| FormulaError::Value)?
    };
    if !(1..=19).contains(&function) || !(0..=7).contains(&option) {
        return Err(FormulaError::Value);
    }
    let hidden = option & 1 != 0;
    let skip = Skip {
        filtered: hidden,
        by_hand: hidden,
        nested: option < 4,
    };
    let sequences = if function >= 14 {
        args.arity(4..=4)?;
        2..3
    } else {
        2..args.len()
    };
    let mut values = Vec::new();
    for i in sequences {
        values.extend(args.aggregated(i, skip)?);
    }
    if option & 2 != 0 {
        values.retain(|v| !matches!(v, Value::Error(_)));
    }
    let count = |keep: fn(&Value) -> bool| {
        Ok(Value::number(
            values.iter().filter(|v| keep(v)).count() as f64
        ))
    };
    match function {
        2 => return count(|v| matches!(v, Value::Number(_))),
        3 => return count(|v| !matches!(v, Value::Empty)),
        _ => {}
    }
    let mut numbers = Vec::new();
    for value in &values {
        match value {
            Value::Number(n) => numbers.push(*n),
            Value::Error(e) => return Err(*e),
            Value::Empty | Value::Text(_) | Value::Bool(_) => {}
        }
    }
    match function {
        1 => mean(&numbers),
        4 => extreme_of(&numbers, true),
        5 => extreme_of(&numbers, false),
        6 => Ok(Value::number(product(&numbers))),
        7 => moment_of(&numbers, true, true),
        8 => moment_of(&numbers, false, true),
        9 => Ok(Value::number(sum(numbers.iter().copied()))),
        10 => moment_of(&numbers, true, false),
        11 => moment_of(&numbers, false, false),
        12 => median_of(numbers),
        13 => mode_of(numbers),
        14 | 15 => nth_of(numbers, args.number(3)?, function == 14),
        _ => {
            let data = ranked(numbers)?;
            match function {
                16 => percentile_of(&data, args.number(3)?),
                17 => quartile_of(&data, args.integer(3)?),
                18 => exclusive(&data, args.number(3)?),
                _ => quartile_exc_of(&data, args.integer(3)?),
            }
        }
    }
}

/// §6.16.64 `SUMPRODUCT( { ForceArray Array A }+ )`: the arrays multiplied place by place and the
/// products added. Each argument is evaluated in array mode (`array.rs`). A non-number element is
/// zero and a logical is 1 or 0, as in the oracle; an error anywhere is the answer; different
/// shapes or an empty argument are `#VALUE!`.
fn sumproduct(args: &mut Args) -> Answer {
    args.arity(1..)?;
    let mut arrays = Vec::with_capacity(args.len());
    for i in 0..args.len() {
        if args.omitted(i) {
            return Err(FormulaError::Value);
        }
        arrays.push(args.array(i));
    }
    // An argument that came to one error is the answer before any shape is compared, as the
    // oracle has it: `SUMPRODUCT([.B1:.B4];NOSUCH(1))` is #NAME?, not #VALUE!.
    if let Some(e) = arrays.iter().find_map(|a| match a.values() {
        [Value::Error(e)] => Some(*e),
        _ => None,
    }) {
        return Err(e);
    }
    let (rows, cols) = (arrays[0].rows, arrays[0].cols);
    if arrays.iter().any(|a| (a.rows, a.cols) != (rows, cols)) {
        return Err(FormulaError::Value);
    }
    let mut products = Vec::with_capacity(rows * cols);
    for place in 0..rows * cols {
        let mut product = 1.0;
        for array in &arrays {
            product *= match &array.values()[place] {
                Value::Number(n) => *n,
                Value::Bool(b) => f64::from(u8::from(*b)),
                Value::Error(e) => return Err(*e),
                Value::Empty | Value::Text(_) => 0.0,
            };
        }
        products.push(product);
    }
    Ok(Value::number(sum(products)))
}

/// §6.16.30 `EVEN` and §6.16.44 `ODD`: to the next integer of the given parity, away from
/// zero. `ODD(0)` is 1, and the sign of the input is kept.
fn step_away(n: f64, period: f64, offset: f64) -> f64 {
    let sign = if n < 0.0 { -1.0 } else { 1.0 };
    sign * (((n.abs() - offset) / period).ceil() * period + offset)
}

/// §6.16.10. Note the parameter order: `ATAN2(x; y)`, the opposite of the C function.
fn atan2(args: &mut Args) -> Answer {
    args.arity(2..=2)?;
    let (x, y) = (args.number(0)?, args.number(1)?);
    if x == 0.0 && y == 0.0 {
        return Err(FormulaError::DivZero);
    }
    Ok(Value::number(y.atan2(x)))
}

/// §6.16.46, and the semantics of the `^` operator (§6.4.6).
fn power(args: &mut Args) -> Answer {
    args.arity(2..=2)?;
    let (base, exponent) = (args.number(0)?, args.number(1)?);
    Ok(Value::number(base.powf(exponent)))
}

/// §6.16.42: the result carries the sign of the *divisor*, so `MOD(-3;2)` is 1 and not -1.
/// Rust's `%` is exact and keeps the sign of the dividend, which is the other convention. Two whole
/// numbers have their exact remainder; with a fraction, one that is only a rounding error is 0
/// (`doc/ods-format.md` §4.1).
fn modulo(args: &mut Args) -> Answer {
    args.arity(2..=2)?;
    let (a, b) = (args.number(0)?, args.number(1)?);
    if b == 0.0 {
        return Err(FormulaError::DivZero);
    }
    Ok(Value::number(remainder(a, b)))
}

/// [`modulo`] of two numbers, the second not 0.
fn remainder(a: f64, b: f64) -> f64 {
    let rest = a % b;
    // `a - rest` is the multiple of `b` next to `a` towards zero, and one step on the other one.
    let step = b.copysign(a);
    let whole = a.fract() == 0.0 && b.fract() == 0.0;
    if rest == 0.0 || !whole && (nearly(a, a - rest) || nearly(a, a - rest + step)) {
        return 0.0;
    }
    if (rest < 0.0) == (b < 0.0) {
        rest
    } else {
        rest + b
    }
}

/// §6.16.40 `LOG(N; Base = 10)`.
fn log(args: &mut Args) -> Answer {
    args.arity(1..=2)?;
    let n = args.number(0)?;
    let base = args.number_or(1, 10.0)?;
    if n <= 0.0 || base <= 0.0 {
        return Err(FormulaError::Num);
    }
    Ok(Value::number(n.log(base)))
}

/// §6.16.32: `FACT(N)` for non-negative `N`, which is truncated to an integer first.
fn fact(args: &mut Args) -> Answer {
    args.arity(1..=1)?;
    let n = args.number(0)?;
    if n < 0.0 {
        return Err(FormulaError::Num);
    }
    // 171! overflows to infinity, which `Value::number` reports as #NUM!, and ends the product.
    let mut product = 1.0;
    for factor in 1..=n as u64 {
        product *= factor as f64;
        if product == f64::INFINITY {
            break;
        }
    }
    Ok(Value::number(product))
}

/// §6.17.5 `ROUND` and §6.17.8 `TRUNC`, which differ only in what they do to the scaled
/// value. Both take an optional digit count, negative meaning left of the decimal point.
///
/// Rust's `f64::round` breaks ties away from zero, which is exactly what §6.17.5 asks for.
fn scaled(args: &mut Args, f: impl Fn(f64) -> f64) -> Answer {
    args.arity(1..=2)?;
    let x = args.number(0)?;
    let digits = if args.omitted(1) { 0 } else { args.integer(1)? };
    Ok(Value::number(at_digits(x, digits, f)))
}

/// `f` applied `digits` places after the decimal point (before it when negative).
pub(super) fn at_digits(x: f64, digits: i64, f: impl Fn(f64) -> f64) -> f64 {
    let scale = 10f64.powi(digits.clamp(-308, 308) as i32);
    f(x * scale) / scale
}

/// A value as a spreadsheet shows it — rounded to fifteen significant digits — for a function
/// about to step it to a whole number. `4.35*100` is `434.99999999999994` and displays as `435`,
/// and LibreOffice steps the shown value (`doc/ods-format.md` §4.1).
///
/// Only below 10^11, where the measurement is consistent; above it the oracle's answer depends on
/// its own binary steps, and a 16-digit integer such as `2^52+1` must not become its 15-digit
/// neighbour.
pub(super) fn shown(x: f64) -> f64 {
    if x.abs() >= 1e11 {
        return x;
    }
    format!("{x:.14e}").parse().unwrap_or(x)
}

/// §6.17.4 `MROUND(A; B)`: the multiple of `B` nearest `A`, and on a tie "the greater one". Both
/// the quotient and the multiple are read as [`shown`], so `MROUND(1.3;0.2)` is the tie it looks
/// like. A multiple of zero is zero, as measured.
fn mround(args: &mut Args) -> Answer {
    let (a, b) = two_required(args)?;
    if b == 0.0 {
        return Ok(Value::Number(0.0));
    }
    let q = shown(a / b);
    let below = q.floor();
    let (lower, upper) = (below * b, (below + 1.0) * b);
    Ok(Value::number(shown(match (q - below).partial_cmp(&0.5) {
        Some(std::cmp::Ordering::Less) => lower,
        Some(std::cmp::Ordering::Greater) => upper,
        _ => lower.max(upper),
    })))
}

/// §6.17.1 `CEILING` and §6.17.3 `FLOOR`: `N` stepped to a multiple of `Significance`. With no or
/// a zero `Mode`, on the number line (`CEILING(-2.5)` is -2); otherwise the magnitude, sign
/// restored (`CEILING(-2.5;;1)` is -3). An empty `Significance` is ±1 with `N`'s sign, a zero in
/// either gives zero, and opposite signs are `#NUM!` whatever the Mode, as the spec and the oracle
/// say. The multiple is read as [`shown`].
fn multiple(args: &mut Args, step: fn(f64) -> f64) -> Answer {
    args.arity(1..=3)?;
    let n = args.number(0)?;
    let significance = if args.omitted(1) {
        1f64.copysign(n)
    } else {
        args.number(1)?
    };
    let magnitude = !args.omitted(2) && args.number(2)? != 0.0;
    if n == 0.0 || significance == 0.0 {
        return Ok(Value::Number(0.0));
    }
    if n.signum() != significance.signum() {
        return Err(FormulaError::Num);
    }
    let q = shown(n / significance);
    // Both signs agree, so the quotient is positive and `step` on it steps the magnitude;
    // on the number line a negative pair needs the opposite step.
    let k = if magnitude || n.is_sign_positive() {
        step(q)
    } else {
        -step(-q)
    };
    Ok(Value::number(shown(k * significance)))
}

/// Excel's `CEILING` and `FLOOR`, carried as `COM.MICROSOFT.CEILING` and `COM.MICROSOFT.FLOOR`
/// (`doc/xlsx-format.md` §5.1): two parameters, the quotient stepped on the number line whatever
/// the signs. A positive `N` with a negative `Significance` is `#NUM!`; a zero gives zero, except
/// `by_zero` for a zero `Significance` (`FLOOR`'s `#DIV/0!`).
fn excel_multiple(args: &mut Args, step: fn(f64) -> f64, by_zero: Option<FormulaError>) -> Answer {
    args.arity(2..=2)?;
    let (n, significance) = (args.number(0)?, args.number(1)?);
    if n == 0.0 {
        return Ok(Value::Number(0.0));
    }
    if significance == 0.0 {
        return by_zero.map_or(Ok(Value::Number(0.0)), Err);
    }
    if n.signum() > significance.signum() {
        return Err(FormulaError::Num);
    }
    Ok(Value::number(shown(
        step(shown(n / significance)) * significance,
    )))
}

/// Excel's `CEILING.PRECISE`, `ISO.CEILING` and `FLOOR.PRECISE`: `N` stepped on the number line to
/// a multiple of `|Significance|` (1 when left out); a zero `Significance` gives zero.
fn precise_multiple(args: &mut Args, step: fn(f64) -> f64, most: usize) -> Answer {
    args.arity(1..=most)?;
    let n = args.number(0)?;
    let significance = if args.omitted(1) {
        1.0
    } else {
        args.number(1)?.abs()
    };
    if n == 0.0 || significance == 0.0 {
        return Ok(Value::Number(0.0));
    }
    Ok(Value::number(shown(
        step(shown(n / significance)) * significance,
    )))
}

/// Excel's `CEILING.MATH` and `FLOOR.MATH( N [ ; Significance [ ; Mode ] ] )`: as
/// [`precise_multiple`], except that a non-zero `Mode` steps a negative `N` the other way —
/// away from zero for `CEILING.MATH`, towards it for `FLOOR.MATH`.
fn math_multiple(args: &mut Args, step: fn(f64) -> f64, other: fn(f64) -> f64) -> Answer {
    args.arity(1..=3)?;
    let n = args.number(0)?;
    let reversed = n.is_sign_negative() && !args.omitted(2) && args.number(2)? != 0.0;
    precise_multiple(args, if reversed { other } else { step }, 3)
}

/// §6.16.48 `QUOTIENT(A; B)`: the integer portion of `A/B`, towards zero.
fn quotient(args: &mut Args) -> Answer {
    let (a, b) = two_required(args)?;
    if b == 0.0 {
        return Err(FormulaError::DivZero);
    }
    Ok(Value::number(shown(a / b).trunc()))
}

/// Two numbers neither of which may be left empty: `MROUND(15.5;)` is an error rather than
/// a multiple of zero, which is the oracle's reading of a parameter with no default.
fn two_required(args: &mut Args) -> Result<(f64, f64), FormulaError> {
    args.arity(2..=2)?;
    if args.omitted(0) || args.omitted(1) {
        return Err(FormulaError::Value);
    }
    Ok((args.number(0)?, args.number(1)?))
}
