// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A filter's comparison with numbers, `> 1000 < 5000`: what it keeps, and how it is typed. What
//! LibreOffice makes of one is measured in `doc/ods-format.md` §5.5.

use grind_core::locale::Locale;
use serde::{Deserialize, Serialize};

use crate::numfmt::{self, Op};

/// One comparison.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Test {
    pub op: Op,
    /// Never a NaN: [`Condition::new`] refuses one.
    pub value: f64,
}

/// One comparison or more, all of which have to hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Condition(Vec<Test>);

impl Eq for Condition {}

impl Condition {
    /// `None` with nothing to compare, or something that is no number.
    #[must_use]
    pub fn new(tests: Vec<Test>) -> Option<Self> {
        let sound = !tests.is_empty() && tests.iter().all(|test| test.value.is_finite());
        sound.then_some(Self(tests))
    }

    #[must_use]
    pub fn tests(&self) -> &[Test] {
        &self.0
    }

    pub(crate) fn and(&mut self, test: Test) {
        self.0.push(test);
    }

    /// Whether a cell is kept: `number` is the one it shows, if it holds one, and `text` what it
    /// shows. Text, nothing and an error are neither more nor less than a number; text spelling
    /// the number equals it.
    pub(crate) fn keeps(&self, number: Option<f64>, text: &str, locale: Option<&Locale>) -> bool {
        self.0.iter().all(|Test { op, value }| {
            let equal = match number {
                Some(n) => same(n, *value),
                None => !text.is_empty() && text == numfmt::spell_number(*value, locale),
            };
            let order = number.filter(|_| !equal).map(|n| n < *value);
            match op {
                Op::Eq => equal,
                Op::Ne => !equal,
                Op::Lt => order == Some(true),
                Op::Gt => order == Some(false),
                Op::Le => equal && number.is_some() || order == Some(true),
                Op::Ge => equal && number.is_some() || order == Some(false),
            }
        })
    }

    /// What a person typed: an operator and a number, once or more, the number as into a cell.
    /// `None` when it is not that.
    #[must_use]
    pub fn read(typed: &str, locale: Option<&Locale>, null_date: i64) -> Option<Self> {
        let mut rest = typed.trim();
        let mut tests = Vec::new();
        while !rest.is_empty() {
            let (op, after) = operator(rest)?;
            let end = after.find(is_operator).unwrap_or(after.len());
            let value = number(&after[..end], locale, null_date)?;
            tests.push(Test { op, value });
            rest = &after[end..];
        }
        Self::new(tests)
    }

    /// [`Condition::read`]'s inverse; a number is spelled as `spell` has it.
    #[must_use]
    pub fn typed(&self, spell: impl Fn(f64) -> String) -> String {
        let tests: Vec<String> = (self.0.iter())
            .map(|test| format!("{} {}", test.op.spelling(), spell(test.value)))
            .collect();
        tests.join(" ")
    }
}

/// Whether `typed` stops at an operator, which may yet become a condition.
pub(crate) fn is_unfinished(typed: &str) -> bool {
    typed.trim_start().starts_with(is_operator) && typed.trim_end().ends_with(is_operator)
}

fn is_operator(c: char) -> bool {
    matches!(c, '<' | '>' | '=' | '≤' | '≥' | '≠' | '!')
}

fn operator(text: &str) -> Option<(Op, &str)> {
    let more = [("≤", Op::Le), ("≥", Op::Ge), ("≠", Op::Ne), ("!=", Op::Ne)];
    (Op::SPELLINGS.into_iter().chain(more))
        .find_map(|(spelling, op)| Some((op, text.strip_prefix(spelling)?)))
}

/// A number, date, time or percentage as a cell reads it, with a currency sign beside it or not.
fn number(typed: &str, locale: Option<&Locale>, null_date: i64) -> Option<f64> {
    let sign = |c: char| !c.is_alphanumeric() && !matches!(c, '-' | '+' | '.' | ',' | '%');
    let typed = typed.trim_matches(sign);
    crate::iso_typed(typed, null_date)
        .or_else(|| crate::per_cent(typed, locale).map(|(n, _)| n))
        .or_else(|| crate::reading::read(typed, locale, false).map(|(n, _)| n))
}

/// Whether two numbers are one, but for what arithmetic in binary leaves over.
fn same(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < a.abs() * 2f64.powi(-48)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(typed: &str) -> Option<Condition> {
        Condition::read(typed, None, crate::formula::date::DEFAULT_NULL_DATE)
    }

    fn tests(typed: &str) -> Vec<(Op, f64)> {
        let condition = read(typed).unwrap_or_else(|| panic!("{typed} is a condition"));
        condition.0.iter().map(|t| (t.op, t.value)).collect()
    }

    #[test]
    fn a_condition_is_read_as_it_is_typed() {
        assert_eq!(tests("> 5000"), [(Op::Gt, 5000.0)]);
        assert_eq!(tests(" >=5,000.50 €"), [(Op::Ge, 5000.5)]);
        assert_eq!(tests("<$-3"), [(Op::Lt, -3.0)]);
        assert_eq!(tests("≠ 50%"), [(Op::Ne, 0.5)]);
        assert_eq!(tests("!= 1"), [(Op::Ne, 1.0)]);
        assert_eq!(tests("<> 1"), [(Op::Ne, 1.0)]);
        assert_eq!(tests("= 2026-01-01"), [(Op::Eq, 46023.0)]);
        assert_eq!(tests("> 1000 < 5000"), [(Op::Gt, 1000.0), (Op::Lt, 5000.0)]);
        assert_eq!(tests("≥1≤2"), [(Op::Ge, 1.0), (Op::Le, 2.0)]);
        for not in ["", "5000", "rewe", ">", "> 1000 <", "> rewe", "> 5 rewe"] {
            assert_eq!(read(not), None, "{not}");
        }
        let german = Locale::parse("de-DE");
        let typed = Condition::read("> 1.000,50", german.as_ref(), 0).unwrap();
        assert_eq!(typed.tests()[0].value, 1000.5);
        let spell = |n| numfmt::spell_number(n, german.as_ref());
        assert_eq!(typed.typed(spell), "> 1000,5");
    }

    #[test]
    fn an_operator_alone_may_become_a_condition() {
        for (typed, unfinished) in [
            (">", true),
            (" > ", true),
            ("> 1000 <", true),
            ("> 5", false),
            ("a >", false),
            ("", false),
        ] {
            assert_eq!(is_unfinished(typed), unfinished, "{typed:?}");
        }
    }

    /// `doc/ods-format.md` §5.5's table.
    #[test]
    fn text_and_nothing_are_only_ever_unequal() {
        let keeps = |typed: &str, number, text| read(typed).unwrap().keeps(number, text, None);
        for (typed, below, at, above, word) in [
            ("< 5", true, false, false, false),
            ("<= 5", true, true, false, false),
            ("> 5", false, false, true, false),
            (">= 5", false, true, true, false),
            ("= 5", false, true, false, false),
            ("<> 5", true, false, true, true),
        ] {
            assert_eq!(keeps(typed, Some(4.0), "4"), below, "4 {typed}");
            assert_eq!(keeps(typed, Some(5.0), "5"), at, "5 {typed}");
            assert_eq!(keeps(typed, Some(6.0), "6"), above, "6 {typed}");
            assert_eq!(keeps(typed, None, "word"), word, "a word {typed}");
            assert_eq!(keeps(typed, None, ""), word, "nothing {typed}");
        }
        assert!(keeps("= 5", None, "5") && !keeps("<> 5", None, "5"));
        assert!(!keeps(">= 5", None, "5"), "text, whatever it spells");
        assert!(keeps("= 0.3", Some(0.1 + 0.2), "0.3"));
        assert!(!keeps("> 0.3", Some(0.1 + 0.2), "0.3"));
        assert!(keeps("> 1 < 5", Some(3.0), "3") && !keeps("> 1 < 5", Some(5.0), "5"));
    }
}
