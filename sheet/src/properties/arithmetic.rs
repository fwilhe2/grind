// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The arithmetic held to exact fractions: how far each answer is from the true one for the
//! numbers as they are stored. `doc/arithmetic.md` states the limits.

use num_rational::BigRational;
use proptest::prelude::*;

use crate::formula::eval::{Address, Engine};
use crate::formula::value::Value;
use crate::model::{Document, Pos};

/// Half a unit in the last place, as part of the number: what rounding once costs.
const ROUNDED: f64 = f64::EPSILON / 2.0;
/// What `value::nearly` takes for a rounding error, at most.
const NEARLY: f64 = 5e-15;

fn exact(n: f64) -> BigRational {
    BigRational::from_float(n).expect("a finite number")
}

fn size(n: &BigRational) -> BigRational {
    if *n < exact(0.0) { -n } else { n.clone() }
}

fn number(formula: &str) -> f64 {
    let doc = Document::default();
    match Engine::new(&doc).eval(formula, Address::new(0, Pos::new(0, 0))) {
        Value::Number(n) => n,
        other => panic!("{formula} is {other:?}"),
    }
}

/// Whether `got` is `want` but for `part` of its size.
fn within(got: f64, want: &BigRational, part: f64) -> bool {
    size(&(exact(got) - want)) <= size(want) * exact(part)
}

/// Amounts, whole numbers, and any bits of a middling size.
fn numbers() -> impl Strategy<Value = f64> {
    prop_oneof![
        (-10_000_000i64..10_000_000, 0i32..5).prop_map(|(n, by)| n as f64 / 10f64.powi(by)),
        (-(1i64 << 53)..1 << 53).prop_map(|n| n as f64),
        (-20i64..20).prop_map(|n| n as f64),
        (1.0..2.0f64, -60i32..60, any::<bool>()).prop_map(|(n, by, minus)| if minus {
            -n
        } else {
            n
        } * 2f64.powi(by)),
    ]
}

fn not_zero() -> impl Strategy<Value = f64> {
    numbers().prop_filter("not 0", |n| *n != 0.0)
}

fn list(numbers: &[f64]) -> String {
    let spelled: Vec<String> = numbers.iter().map(f64::to_string).collect();
    spelled.join(";")
}

proptest! {
    #[test]
    fn plus_and_minus_round_once_or_tidy_a_rounding_error(a in numbers(), b in numbers()) {
        for (op, b) in [('+', b), ('-', -b)] {
            let formula = format!("={a}{op}{}", if op == '-' { format!("({})", -b) } else { format!("({b})") });
            let (got, want) = (number(&formula), exact(a) + exact(b));
            let tidied = got == 0.0 && size(&want) <= exact(a.abs().min(b.abs()) * NEARLY);
            prop_assert!(tidied || within(got, &want, ROUNDED), "{formula} is {got}");
        }
    }

    #[test]
    fn two_numbers_are_less_equal_or_more_and_equal_when_nothing_is_between_them(
        a in numbers(), apart in -40i64..40, b in numbers()
    ) {
        for b in [b, f64::from_bits(a.to_bits().saturating_add_signed(apart))] {
            prop_assume!(b.is_finite());
            let holds = |op: &str| number(&format!("=({a}{op}({b}))*1")) == 1.0;
            let (less, equal, more) = (holds("<"), holds("="), holds(">"));
            prop_assert_eq!(u8::from(less) + u8::from(equal) + u8::from(more), 1, "{} and {}", a, b);
            prop_assert_eq!(holds("<="), less || equal, "{} and {}", a, b);
            prop_assert_eq!(holds(">="), more || equal, "{} and {}", a, b);
            prop_assert_eq!(holds("<>"), !equal, "{} and {}", a, b);
            prop_assert_eq!(number(&format!("={a}-({b})")) == 0.0, equal, "{} and {}", a, b);
        }
    }

    #[test]
    fn times_and_divided_round_once(a in numbers(), b in not_zero()) {
        let times = format!("={a}*({b})");
        prop_assert!(within(number(&times), &(exact(a) * exact(b)), ROUNDED), "{times}");
        let divided = format!("={a}/({b})");
        prop_assert!(within(number(&divided), &(exact(a) / exact(b)), ROUNDED), "{divided}");
    }

    #[test]
    fn a_remainder_of_whole_numbers_is_the_exact_one(
        a in -(1i64 << 53)..1 << 53, by in 0i32..200, b in -(1i64 << 53)..1 << 53
    ) {
        prop_assume!(b != 0);
        let (a, b) = (a as f64 * 2f64.powi(by), b as f64);
        let (x, y) = (exact(a), exact(b));
        let want = &x - &y * (&x / &y).floor();
        let got = number(&format!("=MOD({a};{b})"));
        prop_assert_eq!(exact(got), want, "MOD({};{})", a, b);
    }

    #[test]
    fn a_remainder_is_the_exact_one_rounded_once_or_a_rounding_error_tidied(
        a in numbers(), b in not_zero()
    ) {
        let (x, y) = (exact(a), exact(b));
        let want = &x - &y * (&x / &y).floor();
        let got = number(&format!("=MOD({a};{b})"));
        let short = size(&want).min(size(&(&y - &want)));
        let tidied = got == 0.0 && short <= size(&x) * exact(2.0 * NEARLY);
        prop_assert!(tidied || within(got, &want, ROUNDED), "MOD({a};{b}) is {got}");
        prop_assert!(got == 0.0 || (got < 0.0) == (b < 0.0) && got.abs() <= b.abs());
    }

    #[test]
    fn a_quotient_is_the_exact_one_cut_off(a in numbers(), b in not_zero()) {
        let ratio = exact(a) / exact(b);
        let got = number(&format!("=QUOTIENT({a};{b})"));
        // Fifteen digits of the ratio are read, so one just short of a whole number is that number.
        let whole = within(got, &ratio, 2.0 * NEARLY);
        prop_assert!(whole || within(got, &ratio.trunc(), ROUNDED), "QUOTIENT({a};{b}) is {got}");
    }

    #[test]
    fn rounding_gives_a_number_of_so_many_digits_next_to_the_exact_one(
        x in numbers(), digits in -3i32..7
    ) {
        let ten = exact(10.0);
        let unit = ten.pow(-digits);
        // Fifteen digits of the number are read.
        let blur = size(&exact(x)) * exact(2.0 * NEARLY);
        for (name, most) in [("ROUND", 0.5), ("ROUNDUP", 1.0), ("ROUNDDOWN", 1.0), ("TRUNC", 1.0)] {
            let got = number(&format!("={name}({x};{digits})"));
            let steps = (exact(got) / &unit).round();
            prop_assert!(within(got, &(steps * &unit), 2.0 * ROUNDED), "{name}({x};{digits}) is {got}");
            let off = size(&(exact(got) - exact(x)));
            prop_assert!(off <= &unit * exact(most) + &blur + size(&exact(got)) * exact(ROUNDED), "{name}({x};{digits}) is {got}");
            let grew = size(&exact(got)) - size(&exact(x));
            prop_assert!(name != "ROUNDUP" || grew >= -&blur, "{name}({x};{digits}) is {got}");
            prop_assert!(!name.ends_with('N') && name != "TRUNC" || grew <= blur, "{name}({x};{digits}) is {got}");
        }
    }

    #[test]
    fn adding_up_rounds_once_but_for_a_trace(
        pairs in proptest::collection::vec((numbers(), numbers()), 1..40)
    ) {
        let (xs, ys): (Vec<f64>, Vec<f64>) = pairs.into_iter().unzip();
        let count = xs.len() as f64;
        let zero = || exact(0.0);
        let total = xs.iter().map(|x| exact(*x)).fold(zero(), |a, b| a + b);
        let sizes = xs.iter().map(|x| exact(x.abs())).fold(zero(), |a, b| a + b);
        let trace = &sizes * exact((count * f64::EPSILON).powi(2));

        let got = number(&format!("=SUM({})", list(&xs)));
        let off = size(&(exact(got) - &total));
        prop_assert!(off <= size(&total) * exact(f64::EPSILON) + &trace, "SUM is {got}");

        let got = number(&format!("=AVERAGE({})", list(&xs)));
        let mean = &total / exact(count);
        let off = size(&(exact(got) - &mean));
        prop_assert!(off <= size(&mean) * exact(2.0 * f64::EPSILON) + &trace, "AVERAGE is {got}");

        let products = || xs.iter().zip(&ys).map(|(x, y)| exact(*x) * exact(*y));
        let total = products().fold(zero(), |a, b| a + b);
        let sizes = products().map(|p| size(&p)).fold(zero(), |a, b| a + b);
        let got = number(&format!("=SUMPRODUCT({{{}}};{{{}}})", list(&xs), list(&ys)));
        let off = size(&(exact(got) - &total));
        // Each product is rounded once before it is added.
        prop_assert!(off <= sizes * exact(f64::EPSILON) + trace, "SUMPRODUCT is {got}");
    }
}
