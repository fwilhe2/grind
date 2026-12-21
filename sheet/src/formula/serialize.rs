// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! AST → formula text (ODF 1.4 Part 4 §5), as [`Display`](std::fmt::Display).
//!
//! Parenthesise by precedence, not by memory: an [`Expr::Paren`] the user wrote is kept (§5.5 Note
//! 3), and every other child is bracketed when it binds looser than its parent, so any tree prints
//! as itself. Only the forms §5 says to write are written: `StandardNumber` with a leading digit
//! (§5.3), `;` separators (§5.6), and a range's second sheet omitted when inherited (§5.8), as
//! LibreOffice spells it.
//!
//! [`Bare`] is the same walk with references unbracketed — the display form (`SUM(B2:B4)`) — one
//! flag rather than a second set of precedence rules.

use std::fmt;

use super::lex::{Axis, CellRef, Op, Reference, column_name};
use super::parse::{Expr, POSTFIX_BP, PREFIX_BP, infix_bp};
use super::value::format_number;

/// An expression in display form: references without their `[…]`, everything else as the canonical
/// form spells it.
pub struct Bare<'a>(pub &'a Expr);

impl fmt::Display for Bare<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        expr(f, self.0, DISPLAY, ALONE)
    }
}

/// [`Bare`] between two operators.
struct Flat<'a>(&'a Expr, Between);

impl fmt::Display for Flat<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        expr(f, self.0, DISPLAY, self.1)
    }
}

/// How [`expr`] spells what it writes: `display` is the formula bar's form as a whole, and
/// `bare` whether a reference at this point goes without its brackets, and `array` whether it
/// is inside an inline array, where display form reads a bare `TRUE` as itself.
#[derive(Clone, Copy)]
struct Form {
    display: bool,
    bare: bool,
    array: bool,
}

const CANONICAL: Form = Form {
    display: false,
    bare: false,
    array: false,
};
const DISPLAY: Form = Form {
    display: true,
    bare: true,
    array: false,
};

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        expr(f, self, CANONICAL, ALONE)
    }
}

/// The binding powers of the operators written right before and right after an expression, 0
/// for none: what decides whether a sign or a `%` needs brackets.
#[derive(Clone, Copy)]
struct Between {
    before: u8,
    after: u8,
}

const ALONE: Between = Between {
    before: 0,
    after: 0,
};

fn expr(f: &mut fmt::Formatter<'_>, e: &Expr, form: Form, between: Between) -> fmt::Result {
    match e {
        // Beside a range operator in display form, `1:2` would read as two rows.
        Expr::Number(n) if form.display && !form.bare => {
            let text = number(*n);
            if text.bytes().all(|b| b.is_ascii_digit()) {
                write!(f, "{text}.0")
            } else {
                f.write_str(&text)
            }
        }
        Expr::Number(n) => f.write_str(&number(*n)),
        // §5.4: a literal `"` is written doubled.
        Expr::Text(s) => write!(f, "\"{}\"", s.replace('"', "\"\"")),
        Expr::Error(e) => f.write_str(e.name()),
        Expr::Ref(r) => reference(f, r, form.bare),
        // In display form a bare `S2` is the cell, so a name spelled like one is quoted, and so
        // is any name beside a range operator, where `T:U` is two columns, and a name `TRUE`
        // outside an inline array, which display form reads as the call.
        Expr::Name(name)
            if form.display
                && (!form.bare
                    || super::display::reads_as_reference(name)
                    || (!form.array
                        && (name.eq_ignore_ascii_case("TRUE")
                            || name.eq_ignore_ascii_case("FALSE")))) =>
        {
            write!(f, "$$'{}'", name.replace('\'', "''"))
        }
        Expr::Name(name) => write!(f, "{}", name_text(name)),
        Expr::Array(rows) => {
            let form = Form {
                array: true,
                ..form
            };
            f.write_str("{")?;
            for (r, row) in rows.iter().enumerate() {
                if r > 0 {
                    f.write_str("|")?;
                }
                for (c, element) in row.iter().enumerate() {
                    if c > 0 {
                        f.write_str(";")?;
                    }
                    expr(f, element, form, ALONE)?;
                }
            }
            f.write_str("}")
        }
        Expr::Call { name, args } => {
            write!(f, "{name}(")?;
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    f.write_str(";")?;
                }
                expr(f, arg, form, ALONE)?;
            }
            f.write_str(")")
        }
        Expr::Prefix(op, operand) => {
            f.write_str(op.text())?;
            let between = Between {
                before: PREFIX_BP,
                ..between
            };
            child(f, operand, PREFIX_BP, form, between)
        }
        Expr::Postfix(op, operand) => {
            let between = Between {
                after: POSTFIX_BP,
                ..between
            };
            child(f, operand, POSTFIX_BP, form, between)?;
            f.write_str(op.text())
        }
        Expr::Binary(op, lhs, rhs) => {
            // The range operator over two references (`[Sheet2.C22]:[.C33]`) keeps its brackets:
            // display form would spell it like `[Sheet2.C22:.C33]`, where the second end inherits
            // the sheet.
            let form = Form {
                bare: form.bare && *op != Op::Range,
                ..form
            };
            let bp = infix_bp(*op);
            child(
                f,
                lhs,
                bp,
                form,
                Between {
                    after: bp,
                    ..between
                },
            )?;
            f.write_str(op.text())?;
            // Every infix operator in §5.5 Table 1 is left-associative, so a right
            // child of equal precedence needs brackets: `1-(2-3)` is not `1-2-3`.
            child(
                f,
                rhs,
                bp + 1,
                form,
                Between {
                    before: bp,
                    ..between
                },
            )
        }
        Expr::Paren(inner) => {
            f.write_str("(")?;
            expr(f, inner, form, ALONE)?;
            f.write_str(")")
        }
        Expr::Empty => Ok(()),
    }
}

/// Write `e` as the child of something binding at `parent_bp`, bracketing if it would
/// otherwise re-associate. A sign takes as its operand everything after it that binds tighter
/// than itself, and a `%` everything before it back to an operator that binds as tight, so each
/// is bracketed only by its neighbours: `[.A1]!-[.B2]` is the intersection of a negation, and
/// `[.A1]%:[.B2]` a range from a percentage.
fn child(
    f: &mut fmt::Formatter<'_>,
    e: &Expr,
    parent_bp: u8,
    form: Form,
    between: Between,
) -> fmt::Result {
    if needs_brackets(e, parent_bp, between) {
        f.write_str("(")?;
        expr(f, e, form, ALONE)?;
        f.write_str(")")
    } else {
        expr(f, e, form, between)
    }
}

/// A constant (§5.3 `StandardNumber`) as the shortest text that reads back as the same double:
/// a formula is data, and `format_number`'s 15 digits, which is what a value shows, would change
/// it (`doc/ods-format.md` §3.4). The exponent form outside `[1e-5, 1e15)`, as `format_number`.
fn number(n: f64) -> String {
    if !n.is_finite() || n == 0.0 {
        return format_number(n);
    }
    if (1e-5..1e15).contains(&n.abs()) {
        return format!("{n}");
    }
    let scientific = format!("{n:E}");
    match scientific.split_once('E') {
        Some((mantissa, exponent)) if !exponent.starts_with('-') => {
            format!("{mantissa}E+{exponent}")
        }
        _ => scientific,
    }
}

fn needs_brackets(e: &Expr, parent_bp: u8, between: Between) -> bool {
    match e {
        Expr::Prefix(..) => between.after > PREFIX_BP,
        Expr::Postfix(..) => between.before >= POSTFIX_BP,
        _ => binding_power(e) < parent_bp,
    }
}

/// How tightly an expression holds together. Leaves and anything already bracketed by its
/// own syntax — a call, a parenthesised group — never need help.
fn binding_power(expr: &Expr) -> u8 {
    match expr {
        Expr::Binary(op, _, _) => infix_bp(*op),
        Expr::Postfix(_, _) => POSTFIX_BP,
        Expr::Prefix(_, _) => PREFIX_BP,
        _ => u8::MAX,
    }
}

/// §5.11: a name that is not a plain `Identifier` is written in the `$$'…'` form, which is
/// the only spelling that can carry spaces and punctuation.
fn name_text(name: &str) -> String {
    let plain = !name.is_empty()
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    if plain {
        name.to_owned()
    } else {
        format!("$$'{}'", name.replace('\'', "''"))
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        reference(f, self, false)
    }
}

fn reference(f: &mut fmt::Formatter<'_>, r: &Reference, bare: bool) -> fmt::Result {
    // An external reference keeps its brackets in display form: the `'…'#` part has no unbracketed
    // spelling. So does a lone row or column with no sheet, which would read as a number or a name.
    let half = r.end.is_none()
        && r.start.sheet.is_none()
        && (r.start.col.is_none() || r.start.row.is_none());
    let bare = bare && r.source.is_none() && !half;
    if !bare {
        f.write_str("[")?;
        if let Some(source) = &r.source {
            write!(f, "'{}'#", source.replace('\'', "''"))?;
        }
    }
    cell_ref(f, &r.start, bare)?;
    if let Some(end) = &r.end {
        // §5.8 lets the second end inherit the first's sheet, and omitting it there is
        // both shorter and what the reader will reconstruct.
        let end = if end.sheet == r.start.sheet {
            CellRef {
                sheet: None,
                sheet_absolute: false,
                ..end.clone()
            }
        } else {
            end.clone()
        };
        f.write_str(":")?;
        cell_ref(f, &end, bare)?;
    }
    if !bare {
        f.write_str("]")?;
    }
    Ok(())
}

impl fmt::Display for CellRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        cell_ref(f, self, false)
    }
}

fn cell_ref(f: &mut fmt::Formatter<'_>, c: &CellRef, bare: bool) -> fmt::Result {
    if let Some(sheet) = &c.sheet {
        if c.sheet_absolute {
            f.write_str("$")?;
        }
        // SheetName ::= '$'? [^\].#$']+ — anything outside that set forces the quoted
        // form, and a literal quote inside it is doubled (§5.8). Display form reads an
        // unquoted name only as an identifier, so it quotes every other name.
        let plain = if bare {
            super::display::is_plain_sheet_name(sheet)
        } else {
            !sheet.contains([']', '.', '#', '$', '\'', ' '])
        };
        if !plain || sheet.is_empty() {
            write!(f, "'{}'", sheet.replace('\'', "''"))?;
        } else {
            f.write_str(sheet)?;
        }
    }
    // The dot before the cell is what the brackets make unambiguous; display form drops it
    // when there is no sheet to separate (`B2`), and keeps it when there is (`Data.B2`).
    if !bare || c.sheet.is_some() {
        f.write_str(".")?;
    }
    if let Some(Axis { index, absolute }) = c.col {
        write!(
            f,
            "{}{}",
            if absolute { "$" } else { "" },
            column_name(index)
        )?;
    }
    if let Some(Axis { index, absolute }) = c.row {
        write!(f, "{}{}", if absolute { "$" } else { "" }, index + 1)?;
    }
    Ok(())
}

/// How far each level of a laid-out formula is indented ([`pretty`]).
pub const INDENT: usize = 4;

/// What is never broken, however narrow the width: `B2*C2` over two lines is harder to read
/// than over one, and a deep enough formula would otherwise be broken down to its leaves.
pub const UNBROKEN: usize = 16;

/// An expression in display form laid over several lines for reading (`doc/formula-workbench.md`
/// §3.4). Still one formula: §5.14 allows line breaks between tokens, so it reads back to the same
/// tree. Never stored.
///
/// Whatever fits in `width` at its indent is printed flat by [`Bare`]. A call that does not fit
/// puts each argument on its own line, one level in; an operator chain breaks before each
/// operator; brackets open and close on lines of their own. A range is never broken.
#[must_use]
pub fn pretty(e: &Expr, width: usize) -> String {
    lines(e, width, ALONE).join("\n")
}

fn lines(e: &Expr, width: usize, between: Between) -> Vec<String> {
    let flat = Flat(e, between).to_string();
    if flat.chars().count() <= width.max(UNBROKEN) {
        return vec![flat];
    }
    let inner = width.saturating_sub(INDENT);
    match e {
        Expr::Call { name, args } if !args.is_empty() => {
            let mut out = vec![format!("{name}(")];
            for (i, arg) in args.iter().enumerate() {
                let mut arg = lines(arg, inner, ALONE);
                if i + 1 < args.len() {
                    arg.last_mut().expect("never empty").push(';');
                }
                out.extend(indented(arg, INDENT));
            }
            out.push(")".to_owned());
            out
        }
        Expr::Paren(inner_expr) => bracketed(lines(inner_expr, inner, ALONE)),
        // The range operator keeps its operands' brackets in display form (see `expr`), so
        // it is printed whole rather than taken apart.
        Expr::Binary(op, lhs, rhs) if *op != Op::Range => {
            let bp = infix_bp(*op);
            let mut out = child_lines(
                lhs,
                bp,
                width,
                Between {
                    after: bp,
                    ..between
                },
            );
            let lead = format!("{} ", op.text());
            let rhs = child_lines(
                rhs,
                bp + 1,
                width.saturating_sub(lead.len()),
                Between {
                    before: bp,
                    ..between
                },
            );
            out.extend(led(&lead, rhs));
            out
        }
        Expr::Prefix(op, operand) => {
            let between = Between {
                before: PREFIX_BP,
                ..between
            };
            led(op.text(), child_lines(operand, PREFIX_BP, width, between))
        }
        Expr::Postfix(op, operand) => {
            let between = Between {
                after: POSTFIX_BP,
                ..between
            };
            let mut out = child_lines(operand, POSTFIX_BP, width, between);
            out.last_mut().expect("never empty").push_str(op.text());
            out
        }
        _ => vec![flat],
    }
}

/// [`lines`] for the child of something binding at `parent_bp`, bracketed by [`child`]'s
/// rule — the one rule, so a laid-out formula cannot re-associate where a flat one would not.
fn child_lines(e: &Expr, parent_bp: u8, width: usize, between: Between) -> Vec<String> {
    if needs_brackets(e, parent_bp, between) {
        let flat = format!("({})", Bare(e));
        if flat.chars().count() <= width.max(UNBROKEN) {
            vec![flat]
        } else {
            bracketed(lines(e, width.saturating_sub(INDENT), ALONE))
        }
    } else {
        lines(e, width, between)
    }
}

fn bracketed(inner: Vec<String>) -> Vec<String> {
    let mut out = vec!["(".to_owned()];
    out.extend(indented(inner, INDENT));
    out.push(")".to_owned());
    out
}

/// `lead` in front of the first line, and the rest lined up under what follows it.
fn led(lead: &str, lines: Vec<String>) -> Vec<String> {
    let pad = lead.chars().count();
    let mut lines = lines.into_iter();
    let first = format!("{lead}{}", lines.next().unwrap_or_default());
    std::iter::once(first)
        .chain(indented(lines.collect(), pad))
        .collect()
}

fn indented(lines: Vec<String>, by: usize) -> impl Iterator<Item = String> {
    lines
        .into_iter()
        .map(move |line| format!("{}{line}", " ".repeat(by)))
}

#[cfg(test)]
mod tests {
    use super::super::lex::Op;
    use super::super::parse::parse;
    use super::*;

    fn round_trip(formula: &str) -> String {
        parse(formula).expect(formula).to_string()
    }

    #[test]
    fn references_print_in_the_form_they_were_read_in() {
        for formula in [
            "[.A1]",
            "[.$B$10]",
            "[Sheet2.A1:.B2]",
            "[Sheet1.A1:Sheet3.B2]",
            "[$'It''s'.A1]",
            "[.A:.C]",
            "[.1:.3]",
            "['file:///tmp/other.ods'#Sheet1.A1]",
            "[.AMJ1048576]",
        ] {
            assert_eq!(round_trip(formula), formula);
        }
    }

    #[test]
    fn a_tree_nobody_parsed_still_prints_as_itself() {
        // The reason parenthesisation is computed rather than remembered: this AST has no
        // Paren node, and printing it as `1+2*3` would change what it means.
        let sum = Expr::Binary(
            Op::Add,
            Box::new(Expr::Number(1.0)),
            Box::new(Expr::Number(2.0)),
        );
        let product = Expr::Binary(Op::Mul, Box::new(sum), Box::new(Expr::Number(3.0)));
        assert_eq!(product.to_string(), "(1+2)*3");
    }

    #[test]
    fn a_right_hand_child_of_equal_precedence_keeps_its_brackets() {
        let inner = Expr::Binary(
            Op::Sub,
            Box::new(Expr::Number(2.0)),
            Box::new(Expr::Number(3.0)),
        );
        let outer = Expr::Binary(Op::Sub, Box::new(Expr::Number(1.0)), Box::new(inner));
        assert_eq!(outer.to_string(), "1-(2-3)");
    }

    #[test]
    fn names_that_are_not_identifiers_use_the_dollar_form() {
        assert_eq!(Expr::Name("Total".into()).to_string(), "Total");
        assert_eq!(Expr::Name("year end".into()).to_string(), "$$'year end'");
        assert_eq!(round_trip("=$$'year end'"), "$$'year end'");
    }

    fn laid_out(formula: &str, width: usize) -> String {
        pretty(&parse(formula).expect(formula), width)
    }

    #[test]
    fn what_fits_stays_on_one_line() {
        assert_eq!(laid_out("=SUM([.A1:.A3])*2", 40), "SUM(A1:A3)*2");
    }

    #[test]
    fn a_call_that_does_not_fit_puts_each_argument_on_its_own_line() {
        assert_eq!(
            laid_out("=IF([.B2]>0;ROUND([.B2]*[.C2];2);0)", 20),
            "IF(\n    B2>0;\n    ROUND(B2*C2;2);\n    0\n)"
        );
        assert_eq!(
            laid_out("=IF([.B2]>0;ROUND([.B2]*[.C2]*[.D2]*1.19;2);0)", 20),
            "IF(\n    B2>0;\n    ROUND(\n        B2*C2*D2*1.19;\n        2\n    );\n    0\n)"
        );
    }

    #[test]
    fn a_chain_breaks_before_its_operators() {
        assert_eq!(
            laid_out("=SUM([.A1:.A9])+AVERAGE([.B1:.B9])-MAX([.C1:.C9])", 20),
            "SUM(A1:A9)\n+ AVERAGE(B1:B9)\n- MAX(C1:C9)"
        );
    }

    #[test]
    fn brackets_the_printer_would_add_are_added_here_too() {
        // A tree nobody parsed: (x+2)*3 has no Paren node, and must not print as x+2*3.
        let call = |name: &str| Expr::Call {
            name: name.into(),
            args: vec![Expr::Number(1.0)],
        };
        let sum = Expr::Binary(
            Op::Add,
            Box::new(call("SOMEWHATLONGNAME")),
            Box::new(call("ANOTHERLONGNAME")),
        );
        let product = Expr::Binary(Op::Mul, Box::new(sum), Box::new(Expr::Number(3.0)));
        assert_eq!(
            pretty(&product, 26),
            "(\n    SOMEWHATLONGNAME(1)\n    + ANOTHERLONGNAME(1)\n)\n* 3"
        );
    }

    #[test]
    fn a_short_node_a_range_and_a_leaf_are_never_broken() {
        assert_eq!(laid_out("=ROUND([.B2]*[.C2];2)", 1), "ROUND(B2*C2;2)");
        assert_eq!(laid_out("=[Data.A1:.B2]", 3), "Data.A1:B2");
        assert_eq!(
            laid_out("=\"a long piece of text\"", 3),
            "\"a long piece of text\""
        );
    }

    #[test]
    fn numbers_are_written_in_standard_form() {
        // §5.3: never a leading `.`, even though reading one is allowed.
        assert_eq!(round_trip("=.5"), "0.5");
        assert_eq!(round_trip("=1E+20"), "1E+20");
    }
}
