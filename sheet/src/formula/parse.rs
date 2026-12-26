// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The OpenFormula parser: tokens → AST (ODF 1.4 Part 4 §5).
//!
//! A Pratt parser, transcribing §5.5's Table 1 of binding powers. Its two surprises, both in
//! `PREFIX_BP`: prefix `-` binds tighter than `^` (`-2^2` is `4`), and `^` is left-associative
//! (`2^3^2` is `64`).
//!
//! Not parsed: the automatic-intersection and quoted-label forms (§5.10), outside the Small Group
//! (§2.3.2). They fail as syntax errors.

use grind_core::tr;
use std::ops::Range;

use super::lex::{Op, Reference, SyntaxError, Token, lex_extents};
use super::value::FormulaError;

/// An expression (§5.2). [`Expr::Paren`] is a node because §5.5 Note 3 asks for a user's
/// parentheses to be kept.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f64),
    Text(String),
    Error(FormulaError),
    Ref(Reference),
    /// A named expression (§5.11).
    Name(String),
    Call {
        name: String,
        args: Vec<Expr>,
    },
    /// Prefix `+` or `-` (§5.5).
    Prefix(Op, Box<Expr>),
    /// Postfix `%` (§5.5).
    Postfix(Op, Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    Paren(Box<Expr>),
    /// An omitted parameter, as in `OFFSET([.A1];1;;2)` (§5.6). Distinct from a missing
    /// one: the parameter is present and empty.
    Empty,
    /// An inline array, `{1;2|3;4}` (§5.13): its rows, each the same length.
    Array(Vec<Vec<Expr>>),
}

impl Expr {
    /// This expression with every part `with` answers for replaced by its answer, outermost first:
    /// what is replaced is not looked into. The walk under every rewrite of a formula.
    #[must_use]
    pub(crate) fn replaced(&self, with: &dyn Fn(&Expr) -> Option<Expr>) -> Expr {
        if let Some(new) = with(self) {
            return new;
        }
        let again = |e: &Expr| Box::new(e.replaced(with));
        let all = |row: &Vec<Expr>| row.iter().map(|e| e.replaced(with)).collect();
        match self {
            Expr::Call { name, args } => Expr::Call {
                name: name.clone(),
                args: all(args),
            },
            Expr::Array(rows) => Expr::Array(rows.iter().map(all).collect()),
            Expr::Prefix(op, e) => Expr::Prefix(*op, again(e)),
            Expr::Postfix(op, e) => Expr::Postfix(*op, again(e)),
            Expr::Binary(op, l, r) => Expr::Binary(*op, again(l), again(r)),
            Expr::Paren(e) => Expr::Paren(again(e)),
            Expr::Number(_)
            | Expr::Text(_)
            | Expr::Error(_)
            | Expr::Ref(_)
            | Expr::Name(_)
            | Expr::Empty => self.clone(),
        }
    }
}

/// Binding powers, straight off §5.5 Table 1, lowest precedence first.
pub(crate) fn infix_bp(op: Op) -> u8 {
    match op {
        Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge => 10,
        Op::Concat => 20,
        Op::Add | Op::Sub => 30,
        Op::Mul | Op::Div => 40,
        Op::Pow => 50,
        Op::Percent => POSTFIX_BP,
        Op::Union => 80,
        Op::Intersect => 90,
        Op::Range => 100,
    }
}

pub(crate) const POSTFIX_BP: u8 = 60;
pub(crate) const PREFIX_BP: u8 = 70;

/// How deeply a formula may nest — parentheses, calls and signs. Everything that walks an
/// expression recurses per level, and `((…((1))…))` 3000 deep aborted `grind sheet recalc` on an 8
/// MB stack in a debug build; a nested call costs over 8 KB of stack per level there. Excel stops
/// at 64.
pub const MAX_NESTING: usize = 100;

/// How deep the expression tree may be, which a long operator chain grows without nesting
/// (`=[.A1]+[.A2]+…`, every operator being left-associative). 10000 terms aborted the same debug
/// build; 3000 did not.
pub const MAX_DEPTH: usize = 1024;

/// Parse a `table:formula` value or anything a user typed, with or without the namespace prefix
/// (`of:=`, `doc/ods-format.md` §4) and §5.2's `=` intro. A second `=` (forced recalculation) is
/// dropped.
pub fn parse(formula: &str) -> Result<Expr, SyntaxError> {
    parse_with(formula, false).map(|(expr, _)| expr)
}

/// Where every node of a parsed expression sits in the text: a tree shaped like the [`Expr`]
/// beside it — a call's arguments, a sign's, `%`'s or parentheses' operand, and a binary
/// operator's two sides, in that order. Separate from `Expr` so only the workbench's trace
/// (`doc/formula-workbench.md` §3.1) pays for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    /// `char` offsets into the formula that was parsed, its intro included. An omitted
    /// parameter (§5.6) is an empty range where it would have been.
    pub range: Range<usize>,
    pub children: Vec<Shape>,
}

/// [`parse`], and where each node came from.
pub(crate) fn parse_spanned(formula: &str) -> Result<(Expr, Shape), SyntaxError> {
    parse_with(formula, true).map(|(expr, shape)| (expr, shape.expect("asked for")))
}

fn parse_with(formula: &str, spanned: bool) -> Result<(Expr, Option<Shape>), SyntaxError> {
    let body = strip_intro(formula);
    // The intro is stripped before lexing, so every offset below is relative to `body`;
    // adding it back is what makes the reported position an offset into what was passed in.
    let intro = formula.chars().count() - body.chars().count();
    let (tokens, starts, ends) = lex_extents(body).map_err(|e| shift(e, intro))?;
    let mut p = Parser {
        tokens,
        pos: 0,
        nesting: 0,
        spanned,
    };
    let parsed = p.expr(0).and_then(|(expr, _, shape)| {
        if p.pos == p.tokens.len() {
            Ok((expr, shape))
        } else {
            p.fail(tr!("unexpected trailing input"))
        }
    });
    let length = body.chars().count();
    // The parser counts in tokens, which is the only unit it has; a caller wants a caret.
    let (expr, shape) = parsed.map_err(|e| SyntaxError {
        at: starts.get(e.at).copied().unwrap_or(length) + intro,
        ..e
    })?;
    let shape = spanned.then(|| {
        let start = |token: usize| starts.get(token).copied().unwrap_or(length) + intro;
        in_chars(&shape, &start, &|token: usize| ends[token] + intro)
    });
    Ok((expr, shape))
}

/// A shape counted in tokens → the same shape counted in characters.
fn in_chars(shape: &Shape, start: &dyn Fn(usize) -> usize, end: &dyn Fn(usize) -> usize) -> Shape {
    let range = if shape.range.is_empty() {
        start(shape.range.start)..start(shape.range.start)
    } else {
        start(shape.range.start)..end(shape.range.end - 1)
    };
    Shape {
        range,
        children: shape
            .children
            .iter()
            .map(|child| in_chars(child, start, end))
            .collect(),
    }
}

fn shift(e: SyntaxError, by: usize) -> SyntaxError {
    SyntaxError { at: e.at + by, ..e }
}

/// What a formula says before its expression — `"of:="`, `"="`, `"of:=="`, or nothing — so a
/// rewriter can put it back and renaming one sheet does not respell every formula in the file
/// (R6).
#[must_use]
pub fn intro(formula: &str) -> &str {
    &formula[..formula.len() - strip_intro(formula).len()]
}

/// `of:=` / `=` / `==` → the expression after it (§5.2).
fn strip_intro(formula: &str) -> &str {
    let rest = match formula.find('=') {
        // A namespace prefix is an NCName followed by `:`, and it can only sit before the
        // very first `=`. Anything else before an `=` means there was no intro at all —
        // `[.A1]="x"` is a whole formula whose first `=` is an operator.
        Some(eq) => {
            let head = formula[..eq].trim_start();
            match head.strip_suffix(':') {
                _ if head.is_empty() => &formula[eq + 1..],
                Some(prefix) if !prefix.is_empty() && prefix.chars().all(is_prefix_char) => {
                    &formula[eq + 1..]
                }
                _ => return formula,
            }
        }
        None => return formula,
    };
    // The forced-recalculate marker.
    rest.trim_prefix('=')
}

fn is_prefix_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || c == '.'
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    /// How many parentheses, calls and prefix signs are open around the current token.
    nesting: usize,
    /// Whether to build a [`Shape`] beside the tree. Off for [`parse`], which the evaluator
    /// calls once per formula per evaluation and which should not pay for it.
    spanned: bool,
}

/// What every production returns: the expression, its depth, and — when asked — its shape
/// in *token* indices, which [`in_chars`] turns into characters once at the end.
type Parsed = (Expr, usize, Shape);

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        self.pos += 1;
        token
    }

    /// `at` is a **token index** here; [`parse`] maps it back to a character offset through
    /// the spans the lexer kept, so what a caller sees is always a position in the text.
    fn fail<T>(&self, message: &str) -> Result<T, SyntaxError> {
        Err(SyntaxError {
            message: message.to_owned(),
            at: self.pos,
        })
    }

    /// A node over the tokens from `start` to here, holding `children` — which are dropped
    /// unbuilt when nobody asked for shapes, so `parse` allocates nothing for them.
    fn shape(&self, start: usize, children: impl FnOnce() -> Vec<Shape>) -> Shape {
        Shape {
            range: start..self.pos,
            children: if self.spanned { children() } else { Vec::new() },
        }
    }

    fn expect(&mut self, token: Token, message: &str) -> Result<(), SyntaxError> {
        if self.peek() == Some(&token) {
            self.pos += 1;
            Ok(())
        } else {
            self.fail(message)
        }
    }

    /// Pratt: parse a prefix, then absorb every operator that binds tighter than `min_bp`. Depth
    /// is counted as the tree is built, since a tree too deep to keep is also too deep to drop
    /// safely.
    fn expr(&mut self, min_bp: u8) -> Result<Parsed, SyntaxError> {
        let start = self.pos;
        let (mut lhs, mut depth, mut shape) = self.prefix()?;
        while let Some(&Token::Op(op)) = self.peek() {
            let bp = infix_bp(op);
            // `<=` rather than `<`: every operator in Table 1 is left-associative, and
            // prefix `+`/`-` — the only right-associative ones — never reach this loop.
            if bp <= min_bp {
                break;
            }
            if depth >= MAX_DEPTH {
                return self.fail(&tr!(
                    "the formula is more than {most} operations deep",
                    most = MAX_DEPTH
                ));
            }
            self.pos += 1;
            if op == Op::Percent {
                lhs = Expr::Postfix(op, Box::new(lhs));
                shape = self.shape(start, || vec![shape]);
                depth += 1;
                continue;
            }
            let (rhs, right, right_shape) = self.expr(bp)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
            shape = self.shape(start, || vec![shape, right_shape]);
            depth = depth.max(right) + 1;
        }
        Ok((lhs, depth, shape))
    }

    /// One more level of nesting around `inner` — refused past [`MAX_NESTING`] before the
    /// recursion that would parse it, since the parser recurses per level too.
    fn nested<T>(
        &mut self,
        inner: impl FnOnce(&mut Self) -> Result<T, SyntaxError>,
    ) -> Result<T, SyntaxError> {
        if self.nesting >= MAX_NESTING {
            return self.fail(&tr!(
                "the formula nests more than {most} levels deep",
                most = MAX_NESTING
            ));
        }
        self.nesting += 1;
        let result = inner(self);
        self.nesting -= 1;
        result
    }

    fn prefix(&mut self) -> Result<Parsed, SyntaxError> {
        let start = self.pos;
        let leaf = |p: &Self, expr: Expr| Ok((expr, 1, p.shape(start, Vec::new)));
        match self.next() {
            Some(Token::Number(n)) => leaf(self, Expr::Number(n)),
            Some(Token::Text(s)) => leaf(self, Expr::Text(s)),
            Some(Token::Error(e)) => leaf(self, Expr::Error(e)),
            Some(Token::Ref(r)) => leaf(self, Expr::Ref(r)),
            Some(Token::Name(name)) => leaf(self, Expr::Name(name)),
            Some(Token::Func(name)) => {
                self.expect(Token::LParen, "expected `(` after a function name")?;
                let (args, depth, shapes) = self.nested(Self::args)?;
                let shape = self.shape(start, || shapes);
                Ok((Expr::Call { name, args }, depth + 1, shape))
            }
            Some(Token::LParen) => {
                let (inner, depth, inner_shape) = self.nested(|p| p.expr(0))?;
                self.expect(Token::RParen, "expected `)`")?;
                let shape = self.shape(start, || vec![inner_shape]);
                Ok((Expr::Paren(Box::new(inner)), depth + 1, shape))
            }
            Some(Token::LBrace) => {
                let (rows, depth, shapes) = self.nested(Self::array)?;
                let shape = self.shape(start, || shapes);
                Ok((Expr::Array(rows), depth + 1, shape))
            }
            Some(Token::Op(op @ (Op::Add | Op::Sub))) => {
                let (inner, depth, inner_shape) = self.nested(|p| p.expr(PREFIX_BP))?;
                let shape = self.shape(start, || vec![inner_shape]);
                Ok((Expr::Prefix(op, Box::new(inner)), depth + 1, shape))
            }
            _ => {
                self.pos -= 1;
                self.fail("expected a value")
            }
        }
    }

    /// §5.13 `Array`, the `{` already consumed: rows of one length or more, all the same. A node's
    /// shape lists the elements row by row.
    #[expect(clippy::type_complexity, reason = "one production's three results")]
    fn array(&mut self) -> Result<(Vec<Vec<Expr>>, usize, Vec<Shape>), SyntaxError> {
        let mut rows = vec![Vec::new()];
        let mut shapes = Vec::new();
        let mut deepest = 0;
        loop {
            let (element, depth, shape) = self.expr(0)?;
            deepest = deepest.max(depth);
            rows.last_mut().expect("one row at least").push(element);
            if self.spanned {
                shapes.push(shape);
            }
            match self.next() {
                Some(Token::Semi) => {}
                Some(Token::Pipe) => rows.push(Vec::new()),
                Some(Token::RBrace) => break,
                _ => {
                    self.pos -= 1;
                    return self.fail("expected `;`, `|` or `}`");
                }
            }
        }
        if rows.iter().any(|row| row.len() != rows[0].len()) {
            return self.fail(tr!(
                "every row of an inline array needs the same number of values"
            ));
        }
        Ok((rows, deepest, shapes))
    }

    /// §5.6 `ParameterList`, the `(` already consumed.
    fn args(&mut self) -> Result<(Vec<Expr>, usize, Vec<Shape>), SyntaxError> {
        // "An empty list of parameters is considered a call with 0 parameters, not a call
        // with one parameter that happens to be empty" — TRUE() takes none.
        if self.peek() == Some(&Token::RParen) {
            self.pos += 1;
            return Ok((Vec::new(), 0, Vec::new()));
        }
        let mut args = Vec::new();
        let mut shapes = Vec::new();
        let mut deepest = 0;
        loop {
            let (arg, shape) = if let Some(Token::Semi | Token::RParen) = self.peek() {
                (Expr::Empty, self.shape(self.pos, Vec::new))
            } else {
                let (arg, depth, shape) = self.expr(0)?;
                deepest = deepest.max(depth);
                (arg, shape)
            };
            args.push(arg);
            if self.spanned {
                shapes.push(shape);
            }
            match self.next() {
                Some(Token::Semi) => {}
                Some(Token::RParen) => return Ok((args, deepest, shapes)),
                _ => {
                    self.pos -= 1;
                    return self.fail("expected `;` or `)`");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parse and print again — the shortest way to assert a *shape*, since the serialiser
    /// parenthesises by precedence rather than copying the input's brackets.
    fn shape(formula: &str) -> String {
        parse(formula).expect(formula).to_string()
    }

    #[test]
    fn the_intro_and_its_namespace_prefix_are_stripped() {
        assert_eq!(shape("of:=1+1"), "1+1");
        assert_eq!(shape("=1+1"), "1+1");
        assert_eq!(shape("==1+1"), "1+1"); // forced recalculation (§5.2)
        assert_eq!(shape("1+1"), "1+1"); // Intro is optional
    }

    #[test]
    fn an_equals_that_is_an_operator_is_not_an_intro() {
        assert_eq!(shape("[.A1]=\"x\""), "[.A1]=\"x\"");
    }

    #[test]
    fn precedence_follows_table_1() {
        assert_eq!(shape("=1+2*3"), "1+2*3");
        assert_eq!(shape("=(1+2)*3"), "(1+2)*3"); // §5.5 Note 3: parentheses are kept
        assert_eq!(shape("=1&2=3"), "1&2=3");
        assert_eq!(shape("=1-2-3"), "1-2-3"); // left-associative
    }

    #[test]
    fn prefix_minus_binds_tighter_than_power_and_power_is_left_associative() {
        // Both are §5.5 Note 1, and both are the opposite of most languages: `-2^2` is 4
        // and `2^3^2` is 64. Getting either wrong is silent and wrong by a lot.
        assert_eq!(
            parse("=-2^2").unwrap(),
            Expr::Binary(
                Op::Pow,
                Box::new(Expr::Prefix(Op::Sub, Box::new(Expr::Number(2.0)))),
                Box::new(Expr::Number(2.0))
            )
        );
        // Left-associative, so the *first* `^` is the inner one — and the text needs no
        // brackets to say so, which is why this asserts the tree and not the printout.
        assert_eq!(
            parse("=2^3^2").unwrap(),
            Expr::Binary(
                Op::Pow,
                Box::new(Expr::Binary(
                    Op::Pow,
                    Box::new(Expr::Number(2.0)),
                    Box::new(Expr::Number(3.0))
                )),
                Box::new(Expr::Number(2.0))
            )
        );
    }

    #[test]
    fn percent_is_postfix_and_applies_to_expressions() {
        assert_eq!(shape("=[.B1]%"), "[.B1]%");
        assert_eq!(shape("=1+2%"), "1+2%");
    }

    #[test]
    fn a_call_may_take_no_parameters_or_empty_ones() {
        assert_eq!(
            parse("=TRUE()").unwrap(),
            Expr::Call {
                name: "TRUE".into(),
                args: vec![]
            }
        );
        // §5.6: an empty parameter is a parameter. Dropping it renumbers every one after it.
        assert_eq!(shape("=OFFSET([.A1];1;;2)"), "OFFSET([.A1];1;;2)");
        assert_eq!(shape("=F(;)"), "F(;)");
    }

    #[test]
    fn ranges_and_intersections_bind_tighter_than_arithmetic() {
        assert_eq!(shape("=SUM([.A1]:[.B2])"), "SUM([.A1]:[.B2])");
        assert_eq!(shape("=[.A1:.C4]![.B1:.B5]"), "[.A1:.C4]![.B1:.B5]");
        assert_eq!(shape("=1+[.A1]:[.B2]"), "1+[.A1]:[.B2]");
    }

    #[test]
    fn a_formula_too_deep_to_walk_is_a_syntax_error_rather_than_a_crash() {
        let nested = |n: usize| format!("={}1{}", "(".repeat(n), ")".repeat(n));
        assert!(parse(&nested(MAX_NESTING)).is_ok());
        let error = parse(&nested(100_000)).expect_err("refused");
        assert!(error.message.contains("nests"), "{error:?}");
        let signs = format!("={}1", "-".repeat(100_000));
        assert!(parse(&signs).is_err());
        let calls = format!("={}1{}", "ABS(".repeat(100_000), ")".repeat(100_000));
        assert!(parse(&calls).is_err());

        let chain = |n: usize| format!("={}", vec!["[.A1]"; n].join("+"));
        assert!(parse(&chain(MAX_DEPTH - 1)).is_ok());
        let error = parse(&chain(100_000)).expect_err("refused");
        assert!(error.message.contains("deep"), "{error:?}");
    }

    #[test]
    fn syntax_errors_are_errors_rather_than_a_guess() {
        for formula in [
            "=1+", "=(1", "=SUM(1;", "=)",
            "=SUM 1)",  // §5.14: whitespace may not separate a name from its `(`
            "={1;2|3}", // §5.13: every row as long as the first
            "={}", "={1;;2}", "=1 2",
        ] {
            assert!(parse(formula).is_err(), "{formula} should not parse");
        }
    }

    #[test]
    fn parse_serialize_parse_is_a_fixed_point_for_random_expressions() {
        // Whitespace and number spelling are normalised by the first pass, so the fixed point is
        // `parse(s) == parse(print(parse(s)))`.
        let mut seed = 0x853C_49E6_748F_EA9Bu64;
        let mut rand = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let leaves = [
            "1",
            "0.5",
            "1.5E+20",
            "\"a\"\"b\"",
            "#N/A",
            "[.A1]",
            "[$'Sheet 2'.$B$7]",
            "[.A1:.C9]",
            "MyName",
            "SUM([.A1:.B2];3)",
            "TRUE()",
            "COM.MICROSOFT.X(1)",
        ];
        let ops = [
            "+", "-", "*", "/", "^", "&", "=", "<>", "<=", ":", "!", "%", "-",
        ];
        for _ in 0..500 {
            let mut formula = leaves[(rand() % leaves.len() as u64) as usize].to_owned();
            for _ in 0..(rand() % 4) {
                let op = ops[(rand() % ops.len() as u64) as usize];
                formula = match op {
                    "%" => format!("({formula})%"),
                    "-" if rand() % 2 == 0 => format!("-({formula})"),
                    op => format!(
                        "({formula}){op}{}",
                        leaves[(rand() % leaves.len() as u64) as usize]
                    ),
                };
            }
            let Ok(first) = parse(&formula) else { continue };
            let printed = first.to_string();
            let second = parse(&printed).unwrap_or_else(|e| panic!("{printed}: {e}"));
            assert_eq!(first, second, "{formula}");
            assert_eq!(printed, second.to_string(), "{formula}");
        }
    }
}
