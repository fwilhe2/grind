// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The value model, the error set, and Part 4's implicit conversion operators. Every rule cites
//! its section of ODF 1.4 Part 4, and the choices the spec leaves to the implementation are named:
//!
//! | Left open by | Choice | Why |
//! |---|---|---|
//! | §6.3.5 Text → Number | strict parse, else `#VALUE!` | 0 turns a typo into a plausible wrong answer |
//! | §6.3.12 Text → Logical | `TRUE`/`FALSE` only, else `#VALUE!` | same, and locale-free |
//! | §6.3.14 Number → Text | 15 significant digits, `%G`-style exponent switch | 15 is all LO writes (doc/ods-format.md §3.4) |
//!
//! Comparison and collation are with the operators (§6.4); integer conversion (§6.3.6) differs per
//! function, so it lives with them.

use std::fmt;

/// An error value (§4.6): the seven names of §5.12 Table 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormulaError {
    /// `#NULL!` — an intersection of ranges produced zero cells.
    Null,
    /// `#DIV/0!` — division by zero, including by an empty cell.
    DivZero,
    /// `#VALUE!` — a parameter is of the wrong type.
    Value,
    /// `#REF!` — a reference to a cell that cannot exist.
    Ref,
    /// `#NAME?` — an unrecognised or deleted name. Also where unknown error names land
    /// when read (§5.12).
    Name,
    /// `#NUM!` — domain constraints unmet; input too large or too small.
    Num,
    /// `#N/A` — not available. `NA()` and every failed lookup.
    NA,
}

impl FormulaError {
    /// The name as it is written into a formula and displayed (§5.12).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            FormulaError::Null => "#NULL!",
            FormulaError::DivZero => "#DIV/0!",
            FormulaError::Value => "#VALUE!",
            FormulaError::Ref => "#REF!",
            FormulaError::Name => "#NAME?",
            FormulaError::Num => "#NUM!",
            FormulaError::NA => "#N/A",
        }
    }

    /// The inverse of [`FormulaError::name`], for reading. An unknown error name maps to `#NAME?`
    /// rather than rejecting the document (§5.12); `None` means not an error name at all.
    #[must_use]
    pub fn from_name(s: &str) -> Option<Self> {
        const KNOWN: [FormulaError; 7] = [
            FormulaError::Null,
            FormulaError::DivZero,
            FormulaError::Value,
            FormulaError::Ref,
            FormulaError::Name,
            FormulaError::Num,
            FormulaError::NA,
        ];
        if !s.starts_with('#') {
            return None;
        }
        Some(
            KNOWN
                .into_iter()
                .find(|e| e.name().eq_ignore_ascii_case(s))
                .unwrap_or(FormulaError::Name),
        )
    }
}

impl fmt::Display for FormulaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A value an expression evaluates to.
///
/// [`Empty`](Value::Empty) is an empty cell's value, neither zero nor `""` nor an error (§4.7); it
/// only converts to them, which is how `COUNTBLANK` and the sequence conversions tell it from a
/// typed 0. References are absent: by the time a value exists, a reference has been resolved.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    Error(FormulaError),
}

impl Value {
    /// A number, or `#NUM!` if it is not finite. Every operator and function returns through here,
    /// so a NaN or an infinity never escapes into the grid (§4.3.1), nor a negative zero, which is
    /// what Rust's sum of nothing is.
    #[must_use]
    pub fn number(n: f64) -> Self {
        if n.is_finite() {
            Value::Number(n + 0.0)
        } else {
            Value::Error(FormulaError::Num)
        }
    }

    #[must_use]
    pub fn error(&self) -> Option<FormulaError> {
        match self {
            Value::Error(e) => Some(*e),
            _ => None,
        }
    }

    /// §6.3.5 Conversion to Number. Empty is 0.
    pub(crate) fn to_number(&self) -> Result<f64, FormulaError> {
        match self {
            Value::Number(n) => Ok(*n),
            Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
            Value::Empty => Ok(0.0),
            // §6.3.5 leaves Text implementation-defined between 0, an Error, and a parse.
            Value::Text(s) => parse_number(s).ok_or(FormulaError::Value),
            Value::Error(e) => Err(*e),
        }
    }

    /// §6.3.12 Conversion to Logical.
    pub(crate) fn to_logical(&self) -> Result<bool, FormulaError> {
        match self {
            Value::Bool(b) => Ok(*b),
            Value::Number(n) => Ok(*n != 0.0),
            Value::Empty => Ok(false),
            // Implementation-defined again. Only the two spellings §6.3.14 writes are
            // accepted, so text→logical→text is the identity and no locale is involved.
            Value::Text(s) => {
                if s.eq_ignore_ascii_case("TRUE") {
                    Ok(true)
                } else if s.eq_ignore_ascii_case("FALSE") {
                    Ok(false)
                } else {
                    Err(FormulaError::Value)
                }
            }
            Value::Error(e) => Err(*e),
        }
    }

    /// §6.3.14 Conversion to Text.
    pub(crate) fn to_text(&self) -> Result<String, FormulaError> {
        match self {
            Value::Text(s) => Ok(s.clone()),
            Value::Number(n) => Ok(format_number(*n)),
            Value::Bool(b) => Ok(if *b { "TRUE" } else { "FALSE" }.to_owned()),
            Value::Empty => Ok(String::new()),
            Value::Error(e) => Err(*e),
        }
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Number(n)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Text(s.to_owned())
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<FormulaError> for Value {
    fn from(e: FormulaError) -> Self {
        Value::Error(e)
    }
}

/// The numbers added up, with what each addition rounds off carried along and added at the end
/// (Neumaier's version of Kahan's sum). A sum past the largest number is not finite.
pub(crate) fn sum(numbers: impl IntoIterator<Item = f64>) -> f64 {
    let (mut total, mut lost) = (0.0f64, 0.0);
    for n in numbers {
        let next = total + n;
        lost += if total.abs() >= n.abs() {
            (total - next) + n
        } else {
            (n - next) + total
        };
        total = next;
    }
    total + lost
}

/// Whether `n` is a whole number below 2⁵³, where every one of them is stored exactly.
pub(crate) fn exact(n: f64) -> bool {
    n.fract() == 0.0 && n.abs() < (1u64 << 53) as f64
}

/// Whether two numbers are one but for a rounding error, as LibreOffice compares
/// (`doc/ods-format.md` §4.9): they differ by less than 2⁻⁴⁸ of the smaller, or by less than half a
/// unit of its fifteenth digit. Whole numbers that are stored exactly are compared exactly.
///
/// It does not carry over from a pair to the next, so nothing may be sorted by it.
pub(crate) fn nearly(a: f64, b: f64) -> bool {
    if a == b {
        return true;
    }
    let (apart, least) = ((a - b).abs(), a.abs().min(b.abs()));
    // Half a unit of the fifteenth digit is at most 5E-15 of the number: most pairs end here.
    if apart > least * 5e-15 {
        return false;
    }
    if exact(a) && exact(b) {
        return false;
    }
    apart < least * 2f64.powi(-48) || apart < 5.0 * 10f64.powi(least.log10().floor() as i32 - 15)
}

/// `a + b`, and 0 where only a rounding error is left of them, so that `A1-B1` is 0 whenever `A1=B1`.
pub(crate) fn add(a: f64, b: f64) -> f64 {
    if nearly(a, -b) { 0.0 } else { a + b }
}

/// Text → Number, the strict half of §6.3.5. Locale-free: `.` is the decimal separator and there
/// are no group separators, since a formula's text does not change meaning across a border.
pub(super) fn parse_number(s: &str) -> Option<f64> {
    let s = s.trim_matches(|c: char| c.is_ascii_whitespace());
    let (s, scale) = match s.strip_suffix('%') {
        Some(rest) => (rest.trim_end(), 0.01),
        None => (s, 1.0),
    };
    // Rust's parser accepts `inf` and `nan`, which are not Numbers (§4.3.1).
    s.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .map(|n| n * scale)
}

/// Number → Text (§6.3.14): 15 significant digits, what LibreOffice writes (`doc/ods-format.md`
/// §3.4), and C's `%G` switch to exponent form outside `[1e-5, 1e15)`; a whole number stored exactly
/// shows every digit. Rounding first is what makes `0.1 + 0.2` come back `"0.3"`.
///
/// ponytail: the exponent spelling (`1E+20`) is asserted only against "no whitespace"; loop B will
/// pin it.
#[must_use]
pub fn format_number(n: f64) -> String {
    if n == 0.0 {
        return "0".to_owned(); // also normalises -0.0
    }
    if !n.is_finite() {
        return FormulaError::Num.name().to_owned();
    }
    // One stored exactly keeps every digit, up to sixteen: an account number is not rounded.
    if exact(n) {
        return format!("{n}");
    }
    let exponent = n.abs().log10().floor() as i32;
    if !(-5..15).contains(&exponent) {
        let scientific = format!("{n:.14E}");
        let (mantissa, exponent) = scientific.split_once('E').unwrap_or((&scientific, "0"));
        let exponent: i32 = exponent.parse().unwrap_or(0);
        return format!("{}E{exponent:+}", trim_zeros(mantissa));
    }
    // Round to 15 significant digits, then let Rust print the shortest text that reads back
    // as that same double.
    let rounded: f64 = format!("{n:.14E}").parse().unwrap_or(n);
    format!("{rounded}")
}

fn trim_zeros(mantissa: &str) -> &str {
    match mantissa.trim_end_matches('0').trim_end_matches('.') {
        "" | "-" => "0",
        trimmed => trimmed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- Adding up ---

    #[test]
    fn a_sum_keeps_small_amounts_beside_large_ones() {
        assert_eq!(sum([1e16, 1.0, -1e16]), 1.0);
        assert_eq!(sum([1.0, 1e100, 1.0, -1e100]), 2.0);
        assert_eq!(sum([0.1; 10]), 1.0);
        assert_eq!(sum([]).to_bits(), 0, "0, not -0");
        assert!(!sum([1e308, 1e308, -1e308]).is_finite());
    }

    /// Measured pairs, `doc/ods-format.md` §4.9.
    #[test]
    fn numbers_a_rounding_error_apart_are_nearly_equal() {
        let ulps = |n: f64, by: f64| n + by * 2f64.powi(n.log2().floor() as i32 - 52);
        for (a, b, equal) in [
            (0.1 + 0.2, 0.3, true),
            (1.0, ulps(1.0, 22.0), true),
            (1.0, ulps(1.0, 23.0), false),
            (1.99, ulps(1.99, 31.0), true),
            (1.99, ulps(1.99, 32.0), false),
            (3.0, ulps(3.0, 23.0), true),
            (3.0, ulps(3.0, 24.0), false),
            (0.3, ulps(0.3, 17.0), true),
            (0.3, ulps(0.3, 20.0), false),
            (1000.1, ulps(1000.1, 40.0), true),
            (1000.1, ulps(1000.1, 44.0), false),
            (1.0, 0.999_999_999_999_997, true),
            (1.0, 0.999_999_999_999_996, false),
            (1_000_000_000_000_001.0, 1_000_000_000_000_002.0, false),
            (9_007_199_254_740_991.0, 9_007_199_254_740_990.0, false),
            (9_007_199_254_740_992.0, 9_007_199_254_740_991.0, true),
            (100_000_000_000_000.1, 100_000_000_000_000.2, true),
            (1e20, 1e20 + 1e5, true),
            (1e-20, 0.0, false),
            (1e-300, 2e-300, false),
            (1e-20, -1e-20, false),
        ] {
            assert_eq!(nearly(a, b), equal, "{a} and {b}");
            assert_eq!(nearly(b, a), equal, "{b} and {a}");
            assert_eq!(nearly(-a, -b), equal, "-{a} and -{b}");
            assert_eq!(add(a, -b) == 0.0, equal, "{a} less {b}");
        }
    }

    proptest::proptest! {
        /// Whole multiples of 2⁻³² add up exactly as integers, which is what the sum is held to.
        #[test]
        fn a_sum_is_the_exact_one_but_for_its_last_bit(
            parts in proptest::collection::vec((-(1i64 << 40)..1 << 40, 0u32..50), 0..200)
        ) {
            let whole: Vec<i128> = parts.iter().map(|(n, by)| i128::from(*n) << by).collect();
            let unit = 2f64.powi(-32);
            let got = sum(whole.iter().map(|n| *n as f64 * unit));
            let exact = whole.iter().sum::<i128>() as f64 * unit;
            let size = whole.iter().map(|n| n.unsigned_abs()).sum::<u128>() as f64 * unit;
            let count = whole.len() as f64;
            let limit = f64::EPSILON * exact.abs() + (count * f64::EPSILON).powi(2) * size;
            proptest::prop_assert!((got - exact).abs() <= limit, "{got} for {exact}");
        }
    }

    // --- §4.6 / §5.12, the error set ---

    #[test]
    fn error_names_round_trip_and_unknown_ones_become_name() {
        for e in [
            FormulaError::Null,
            FormulaError::DivZero,
            FormulaError::Value,
            FormulaError::Ref,
            FormulaError::Name,
            FormulaError::Num,
            FormulaError::NA,
        ] {
            assert_eq!(FormulaError::from_name(e.name()), Some(e));
        }
        // §5.12: an unsupported error name is still an error, mapped onto one we have.
        assert_eq!(
            FormulaError::from_name("#GETTING_DATA"),
            Some(FormulaError::Name)
        );
        assert_eq!(FormulaError::from_name("NOT_AN_ERROR"), None);
    }

    #[test]
    fn every_conversion_propagates_an_error_unchanged() {
        // §6.3.1: "any conversion operation applied to a value of type Error returns the
        // same value" — the rule the whole error model rests on.
        let v = Value::Error(FormulaError::DivZero);
        assert_eq!(v.to_number(), Err(FormulaError::DivZero));
        assert_eq!(v.to_logical(), Err(FormulaError::DivZero));
        assert_eq!(v.to_text(), Err(FormulaError::DivZero));
    }

    #[test]
    fn a_non_finite_result_becomes_num_rather_than_reaching_the_grid() {
        assert_eq!(
            Value::number(f64::INFINITY),
            Value::Error(FormulaError::Num)
        );
        assert_eq!(Value::number(f64::NAN), Value::Error(FormulaError::Num));
        assert_eq!(Value::number(1.5), Value::Number(1.5));
    }

    // --- §6.3.5 Conversion to Number ---

    #[test]
    fn conversion_to_number_follows_the_table() {
        assert_eq!(Value::Number(1.5).to_number(), Ok(1.5));
        assert_eq!(Value::Bool(true).to_number(), Ok(1.0));
        assert_eq!(Value::Bool(false).to_number(), Ok(0.0));
        assert_eq!(Value::Empty.to_number(), Ok(0.0)); // §6.3.5, empty cell
        assert_eq!(Value::from("  -2.5e3 ").to_number(), Ok(-2500.0));
        assert_eq!(Value::from("50%").to_number(), Ok(0.5)); // §4.3.5 Percentage
        assert_eq!(Value::from("seven").to_number(), Err(FormulaError::Value));
        assert_eq!(Value::from("").to_number(), Err(FormulaError::Value));
        assert_eq!(Value::from("1,000").to_number(), Err(FormulaError::Value));
    }

    #[test]
    fn infinity_cannot_be_spelled_into_existence_as_text() {
        // Rust's f64 parser accepts all of these; §4.3.1 does not.
        for s in ["inf", "-infinity", "NaN", "nan"] {
            assert_eq!(Value::from(s).to_number(), Err(FormulaError::Value), "{s}");
        }
    }

    // --- §6.3.12 Conversion to Logical ---

    #[test]
    fn conversion_to_logical_follows_the_table() {
        assert_eq!(Value::Number(0.0).to_logical(), Ok(false));
        assert_eq!(Value::Number(-3.0).to_logical(), Ok(true)); // nonzero, not "positive"
        assert_eq!(Value::Empty.to_logical(), Ok(false));
        assert_eq!(Value::from("true").to_logical(), Ok(true));
        assert_eq!(Value::from("FALSE").to_logical(), Ok(false));
        assert_eq!(Value::from("1").to_logical(), Err(FormulaError::Value));
    }

    // --- §6.3.14 Conversion to Text ---

    #[test]
    fn conversion_to_text_follows_the_table() {
        assert_eq!(Value::Bool(true).to_text(), Ok("TRUE".into()));
        assert_eq!(Value::Bool(false).to_text(), Ok("FALSE".into()));
        assert_eq!(Value::Empty.to_text(), Ok(String::new()));
        assert_eq!(Value::from("as is").to_text(), Ok("as is".into()));
    }

    #[test]
    fn numbers_print_at_fifteen_significant_digits() {
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(1.0 / 3.0), "0.333333333333333");
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(42.0), "42");
        assert_eq!(format_number(1e14), "100000000000000");
    }

    #[test]
    fn very_large_and_very_small_numbers_switch_to_exponent_form() {
        assert_eq!(format_number(1e20), "1E+20");
        assert_eq!(format_number(-1.5e-7), "-1.5E-7");
        assert_eq!(format_number(1e-5), "0.00001"); // the boundary stays plain
    }

    #[test]
    fn text_never_contains_whitespace() {
        // §6.3.14 says so outright, and it is the easy one to break with a thousands group.
        for n in [1_234_567.0, -0.5, 1e300, f64::MIN_POSITIVE] {
            let s = format_number(n);
            assert!(!s.contains(char::is_whitespace), "{s:?}");
        }
    }

    // --- §6.3.7 Conversion to NumberSequence ---
}

#[cfg(kani)]
mod proofs {
    use super::*;

    /// Whatever a function works out: no infinity, no NaN and no negative zero is a number.
    #[kani::proof]
    fn a_number_is_finite_and_never_a_negative_zero() {
        let n: f64 = kani::any();
        match Value::number(n) {
            Value::Number(kept) => {
                assert!(kept.is_finite() && kept == n && (kept != 0.0 || kept.is_sign_positive()));
            }
            other => assert!(!n.is_finite() && other == Value::Error(FormulaError::Num)),
        }
    }
}
