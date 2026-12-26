// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Excel's A1 expression syntax → [`grind_sheet::formula::parse::Expr`], the AST the ODF parser
//! builds.
//!
//! **Parsed, never rewritten with string surgery.** A translated formula is built as a tree and
//! printed by the canonical serialiser, so it is one our own parser could have produced, or it is
//! not translated at all. The brackets, leading dot, `;` separators and §5.8's inherited sheet all
//! come out of `Display for Expr`. The differences, in the order a formula meets them
//! (`doc/xlsx-import.md` Part II §3):
//!
//! | Excel | OpenFormula |
//! |---|---|
//! | `A1`, `$A$1`, `Sheet1!A1`, `'My Sheet'!A1` | `[.A1]`, `[.$A$1]`, `[Sheet1.A1]`, `['My Sheet'.A1]` |
//! | `Sheet1:Sheet3!A1` | `[Sheet1.A1:Sheet3.A1]` — §4.8's cuboid |
//! | `A:A`, `1:1` | `[.A:.A]`, `[.1:.1]` |
//! | `,` between arguments | `;` (§5.6) |
//! | `TRUE`, `FALSE` | `TRUE()`, `FALSE()` (§6.15) |
//! | `_xlfn.XLOOKUP` | `XLOOKUP` — the prefix marks a function older readers lacked |
//! | `@A1`, `_xlfn.SINGLE(A1)` | `[.A1]` — the implicit-intersection marker, dropped |
//!
//! **Semantics are never translated.** A function whose Excel meaning differs from OpenFormula's
//! under the same name travels under the name meaning Excel's; Excel's cached value is carried
//! either way.
//!
//! What cannot be carried is a [`Refusal`] — a **named class**, never a silent pass-through. The
//! cell keeps Excel's cached value, loses its formula, and is counted.

use crate::tables::Scope;
use grind_core::tr_later;
use grind_sheet::formula::lex::{Axis, CellRef, Op, Reference};
use grind_sheet::formula::parse::Expr;
use grind_sheet::formula::value::FormulaError;
// The core parser's limits, so a workbook cannot hand the suite a tree its own formulas could
// not have: one too deep to walk, or to drop, without taking the stack.
use grind_sheet::formula::parse::{MAX_DEPTH, MAX_NESTING};
use grind_sheet::{MAX_COLS, MAX_ROWS};

use crate::report::Dropped;

/// Why a formula was not translated: a *class* of expression, so an exclusion can be counted,
/// explained and looked for. [`Refusal::Syntax`] is the only open-ended one — malformed, or a
/// construct not yet named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Refusal {
    /// `<f t="array">` whose range does not start at its own cell or overlaps an array read
    /// before it. Never returned by [`translate`]: a fact about the cell, here so that every lost
    /// formula has a class.
    Array,
    /// An inline array holding an element that is no number, string or logical value, such as
    /// `{1,#N/A}`: LibreOffice computes no such array (§5.13).
    InlineArray,
    /// `Table1[Column]`, `Sales[[#This Row],[Amount]]` — a structured reference. It names a
    /// table's column rather than a range, and the model has no tables.
    StructuredReference,
    /// `[1]Sheet1!A1` — a reference into another workbook. Never followed: a link resolves to
    /// a path chosen by whoever sent the file.
    ExternalLink,
    /// Nothing this grammar recognises.
    Syntax,
    /// A name that is sheet-local where the formula stands and was dropped
    /// (`Dropped::SheetLocalName`): a formula still naming it would name nothing, or a global name
    /// of the same spelling. Decided by the sheet reader, which knows where the formula is.
    SheetLocalName,
}

impl Refusal {
    /// The [`Dropped`] kind this refusal counts as, where one exists — only for a construct the
    /// model has no home for. The rest are formulas ODF could hold, recorded in
    /// [`crate::Report::untranslated`].
    #[must_use]
    pub fn dropped(self) -> Option<Dropped> {
        match self {
            Refusal::Array => Some(Dropped::ArrayFormula),
            Refusal::StructuredReference => Some(Dropped::StructuredReference),
            Refusal::ExternalLink => Some(Dropped::ExternalLink),
            Refusal::InlineArray | Refusal::Syntax | Refusal::SheetLocalName => None,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Refusal::Array => tr_later!("array formula"),
            Refusal::InlineArray => tr_later!("inline array"),
            Refusal::StructuredReference => tr_later!("structured reference"),
            Refusal::ExternalLink => tr_later!("external link"),
            Refusal::Syntax => tr_later!("unreadable expression"),
            Refusal::SheetLocalName => tr_later!("sheet-local name"),
        }
    }
}

/// `<f>`'s text → an expression, or the class that stopped it. A leading `=` is accepted, though
/// `<f>` never has one.
pub fn translate(src: &str) -> Result<Expr, Refusal> {
    translate_in(src, None)
}

/// [`translate`], with the workbook's tables to hand: a structured reference then becomes the
/// range it names, where without a scope it is refused.
pub(crate) fn translate_in(src: &str, scope: Option<&Scope<'_>>) -> Result<Expr, Refusal> {
    let chars: Vec<char> = src.trim().trim_prefix('=').chars().collect();
    if chars.is_empty() {
        return Err(Refusal::Syntax);
    }
    let mut p = Parser {
        src: &chars,
        at: 0,
        nesting: 0,
        scope,
    };
    let (expr, _) = p.expr(0)?;
    p.space();
    if p.at == p.src.len() {
        Ok(expr)
    } else {
        Err(Refusal::Syntax)
    }
}

// ---- binding powers ----
//
// §5.5's Table 1, which Excel agrees with, surprises included: prefix `-` binds tighter than `^`
// (`-2^2` is 4) and `^` is left-associative (`2^3^2` is 64). Copied because `formula::parse`'s are
// `pub(crate)`; a test parses the same expressions both ways.

const CMP_BP: u8 = 10;
const CONCAT_BP: u8 = 20;
const ADD_BP: u8 = 30;
const MUL_BP: u8 = 40;
const POW_BP: u8 = 50;
const PREFIX_BP: u8 = 70;
/// `:` as a binary operator, for a range whose far end is computed —
/// `H2:INDIRECT(ADDRESS(ROW()-1,COLUMN()))` — which [`Parser::reference`] cannot take whole. ODF
/// holds it (§5.8) and the core reads it back.
const RANGE_BP: u8 = 100;
/// A space between two references, Excel's intersection: OpenFormula's `!`.
const INTERSECT_BP: u8 = 90;

struct Parser<'a> {
    src: &'a [char],
    at: usize,
    /// Parentheses, calls, signs and `@` markers open around the cursor — held to the core
    /// parser's own [`MAX_NESTING`], since what this produces is walked by the same code.
    nesting: usize,
    scope: Option<&'a Scope<'a>>,
}

/// One end of a reference, before it is known whether there is a second.
#[derive(Clone, Copy)]
struct Part {
    col: Option<Axis>,
    row: Option<Axis>,
}

impl Part {
    fn is_cell(self) -> bool {
        self.col.is_some() && self.row.is_some()
    }

    /// Two ends of one range have to name the same kind of thing: `A1:B2`, `A:C`, `1:3`.
    fn same_shape(self, other: Part) -> bool {
        self.col.is_some() == other.col.is_some() && self.row.is_some() == other.row.is_some()
    }
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.src.get(self.at).copied()
    }

    fn at_is(&self, offset: usize, c: char) -> bool {
        self.src.get(self.at + offset) == Some(&c)
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.at += 1;
        }
        found
    }

    /// Skip whitespace; say whether there was any, because a space between two references is
    /// Excel's intersection operator rather than layout.
    fn space(&mut self) -> bool {
        let start = self.at;
        while matches!(self.peek(), Some(' ' | '\t' | '\r' | '\n')) {
            self.at += 1;
        }
        self.at > start
    }

    // ---- the Pratt loop ----

    /// One more level of nesting around `inner`, refused past [`MAX_NESTING`] as unreadable.
    fn nested<T>(
        &mut self,
        inner: impl FnOnce(&mut Self) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        if self.nesting >= MAX_NESTING {
            return Err(Refusal::Syntax);
        }
        self.nesting += 1;
        let result = inner(self);
        self.nesting -= 1;
        result
    }

    /// Every expression comes back with its tree's depth, counted as it is built — a chain
    /// refused only once built would be too deep to drop safely.
    fn expr(&mut self, min_bp: u8) -> Result<(Expr, usize), Refusal> {
        let (mut lhs, mut depth) = self.prefix()?;
        loop {
            let before = self.at;
            let spaced = self.space();
            let (op, bp, len) = match self.peek_infix() {
                Some(infix) => infix,
                // Whitespace, and then something that starts an operand: the two are one
                // expression, which means this space *is* the intersection operator.
                None if spaced && self.starts_operand() => (Op::Intersect, INTERSECT_BP, 0),
                None => break,
            };
            if bp < min_bp {
                // The space is an operator the caller may bind; it is not layout to skip.
                self.at = before;
                break;
            }
            if depth >= MAX_DEPTH {
                return Err(Refusal::Syntax);
            }
            self.at += len;
            // Every binary operator here is left-associative, `^` included (§5.5 Table 1).
            let (rhs, right) = self.expr(bp + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
            depth = depth.max(right) + 1;
        }
        Ok((lhs, depth))
    }

    /// The operator at the cursor, its binding power, and how many characters it is.
    fn peek_infix(&self) -> Option<(Op, u8, usize)> {
        Some(match self.peek()? {
            '<' if self.at_is(1, '>') => (Op::Ne, CMP_BP, 2),
            '<' if self.at_is(1, '=') => (Op::Le, CMP_BP, 2),
            '>' if self.at_is(1, '=') => (Op::Ge, CMP_BP, 2),
            '<' => (Op::Lt, CMP_BP, 1),
            '>' => (Op::Gt, CMP_BP, 1),
            '=' => (Op::Eq, CMP_BP, 1),
            '&' => (Op::Concat, CONCAT_BP, 1),
            '+' => (Op::Add, ADD_BP, 1),
            '-' => (Op::Sub, ADD_BP, 1),
            '*' => (Op::Mul, MUL_BP, 1),
            '/' => (Op::Div, MUL_BP, 1),
            '^' => (Op::Pow, POW_BP, 1),
            ':' => (Op::Range, RANGE_BP, 1),
            _ => return None,
        })
    }

    /// Could an operand begin here? Asked only to tell an intersection from trailing space.
    fn starts_operand(&self) -> bool {
        matches!(
            self.peek(),
            Some(c) if c.is_alphanumeric() || matches!(c, '$' | '\'' | '(' | '#' | '"' | '@' | '[' | '{' | '_' | '.')
        )
    }

    fn prefix(&mut self) -> Result<(Expr, usize), Refusal> {
        self.space();
        if let Some(sign @ ('-' | '+')) = self.peek() {
            self.at += 1;
            let op = if sign == '-' { Op::Sub } else { Op::Add };
            let (inner, depth) = self.nested(|p| p.expr(PREFIX_BP))?;
            Ok((Expr::Prefix(op, Box::new(inner)), depth + 1))
        } else {
            let (mut expr, mut depth) = self.primary()?;
            // Postfix `%`, which may repeat: `A1%%` is a hundredth of a hundredth. Whitespace
            // before it is looked past, not consumed: only the caller can tell an intersection
            // from layout.
            loop {
                let save = self.at;
                self.space();
                if self.peek() != Some('%') {
                    self.at = save;
                    break;
                }
                if depth >= MAX_DEPTH {
                    return Err(Refusal::Syntax);
                }
                self.at += 1;
                expr = Expr::Postfix(Op::Percent, Box::new(expr));
                depth += 1;
            }
            Ok((expr, depth))
        }
    }

    fn primary(&mut self) -> Result<(Expr, usize), Refusal> {
        self.space();
        match self.peek().ok_or(Refusal::Syntax)? {
            // The implicit-intersection marker of a pre-dynamic-array formula: "one cell of this",
            // which a non-array evaluator does anyway, so it is dropped.
            '@' => {
                self.at += 1;
                self.nested(Self::primary)
            }
            '{' => Ok((self.inline_array()?, 2)),
            '[' => Err(Refusal::ExternalLink),
            '"' => Ok((self.string()?, 1)),
            '#' => Ok((self.error_literal()?, 1)),
            '(' => {
                self.at += 1;
                let (mut inner, mut depth) = self.nested(|p| p.expr(0))?;
                self.space();
                // `(A1:A2,C1:C2)` — a comma here is not an argument separator, so it is the
                // union operator wearing the only disguise it has: OpenFormula's `~`, which the
                // writer brackets where precedence needs it.
                let union = self.peek() == Some(',');
                while self.eat(',') {
                    let (next, right) = self.nested(|p| p.expr(0))?;
                    if depth.max(right) >= MAX_DEPTH {
                        return Err(Refusal::Syntax);
                    }
                    inner = Expr::Binary(Op::Union, Box::new(inner), Box::new(next));
                    depth = depth.max(right) + 1;
                    self.space();
                }
                if !self.eat(')') {
                    return Err(Refusal::Syntax);
                }
                if union {
                    Ok((inner, depth))
                } else {
                    Ok((Expr::Paren(Box::new(inner)), depth + 1))
                }
            }
            c if c.is_ascii_digit()
                || c == '.'
                || c == '$'
                || c == '\''
                || c.is_alphabetic()
                || c == '_' =>
            {
                self.operand()
            }
            _ => Err(Refusal::Syntax),
        }
    }

    /// A number, a reference, a function call or a name — the four things that start with a
    /// letter, a digit, a `$` or a quote, told apart by what follows rather than by a table.
    fn operand(&mut self) -> Result<(Expr, usize), Refusal> {
        // A digit can only begin a number or a whole-row reference (`1:1`), never a name, so
        // the word branch below is never reached for one.
        let numeric = matches!(self.peek(), Some(c) if c.is_ascii_digit() || c == '.');
        // A function name is a word with a `(` immediately after it, and nothing else is
        // (§5.14). Asking first is what keeps `SUM(` from being read as a column reference.
        let save = self.at;
        if let Some(word) = self.word() {
            match self.peek() {
                Some('(') => return self.nested(|p| p.call(&word)),
                // `Sales[Amount]` — the word names a table.
                Some('[') => return self.structured(&word),
                _ => self.at = save,
            }
        }
        if let Some(reference) = self.reference()? {
            return Ok((Expr::Ref(reference), 1));
        }
        if numeric {
            return Ok((self.number()?, 1));
        }
        if let Some(word) = self.word() {
            // §6.15: Excel writes the two booleans as bare words, OpenFormula as calls.
            let leaf = match word.to_ascii_uppercase().as_str() {
                "TRUE" => Expr::Call {
                    name: "TRUE".into(),
                    args: Vec::new(),
                },
                "FALSE" => Expr::Call {
                    name: "FALSE".into(),
                    args: Vec::new(),
                },
                _ => Expr::Name(word),
            };
            return Ok((leaf, 1));
        }
        Err(Refusal::Syntax)
    }

    /// `{1,2;3,4}`, the cursor on the `{`: Excel's `,` between columns and `;` between rows are
    /// OpenFormula's `;` and `|` (§5.13). A logical value is written bare, as LibreOffice writes
    /// and reads it inside an array.
    fn inline_array(&mut self) -> Result<Expr, Refusal> {
        self.at += 1;
        let mut rows = vec![Vec::new()];
        loop {
            self.space();
            let element = match self.peek() {
                Some('"') => self.string()?,
                Some('-') => {
                    self.at += 1;
                    Expr::Prefix(Op::Sub, Box::new(self.number()?))
                }
                Some('+') => {
                    self.at += 1;
                    self.number()?
                }
                Some(c) if c.is_ascii_digit() || c == '.' => self.number()?,
                _ => match self.word().map(|word| word.to_ascii_uppercase()) {
                    Some(word) if word == "TRUE" || word == "FALSE" => Expr::Name(word),
                    _ => return Err(Refusal::InlineArray),
                },
            };
            rows.last_mut().ok_or(Refusal::Syntax)?.push(element);
            self.space();
            if self.eat(';') {
                rows.push(Vec::new());
            } else if self.eat('}') {
                break;
            } else if !self.eat(',') {
                return Err(Refusal::Syntax);
            }
        }
        if rows.iter().any(|row| row.len() != rows[0].len()) {
            return Err(Refusal::Syntax);
        }
        Ok(Expr::Array(rows))
    }

    /// `Sales[…]`, the cursor on the `[`: the range the table says it is, or the refusal.
    fn structured(&mut self, table: &str) -> Result<(Expr, usize), Refusal> {
        // Brackets nest (`[[#This Row],[Amount]]`) and `'` escapes the next character.
        let open = self.at;
        let mut depth = 0usize;
        loop {
            match self.peek().ok_or(Refusal::Syntax)? {
                '\'' => self.at += 2,
                '[' => {
                    depth += 1;
                    self.at += 1;
                }
                ']' => {
                    depth -= 1;
                    self.at += 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => self.at += 1,
            }
        }
        let body: String = self.src[open + 1..self.at - 1].iter().collect();
        match self.scope.and_then(|scope| scope.resolve(table, &body)) {
            Some(reference) => Ok((Expr::Ref(reference), 1)),
            None => Err(Refusal::StructuredReference),
        }
    }

    fn call(&mut self, word: &str) -> Result<(Expr, usize), Refusal> {
        self.at += 1; // the `(`
        let name = function_name(word);
        let mut args = Vec::new();
        let mut deepest = 0;
        self.space();
        if !self.eat(')') {
            loop {
                self.space();
                // An omitted parameter is present and empty: `OFFSET(A1,1,,2)`.
                args.push(if matches!(self.peek(), Some(',' | ')')) {
                    Expr::Empty
                } else {
                    let (arg, depth) = self.expr(0)?;
                    deepest = deepest.max(depth);
                    arg
                });
                self.space();
                if self.eat(',') {
                    continue;
                }
                if self.eat(')') {
                    break;
                }
                return Err(Refusal::Syntax);
            }
        }
        // `_xlfn.SINGLE(x)` means `@x`. The marker is required: a workbook may define a macro
        // function called `SINGLE`, and unwrapping that would change what the cell says.
        if name == "SINGLE" && args.len() == 1 && word != name {
            return Ok((args.remove(0), deepest));
        }
        Ok((Expr::Call { name, args }, deepest + 1))
    }

    fn string(&mut self) -> Result<Expr, Refusal> {
        self.at += 1;
        let mut out = String::new();
        loop {
            match self.peek().ok_or(Refusal::Syntax)? {
                '"' if self.at_is(1, '"') => {
                    out.push('"');
                    self.at += 2;
                }
                '"' => {
                    self.at += 1;
                    return Ok(Expr::Text(out));
                }
                c => {
                    out.push(c);
                    self.at += 1;
                }
            }
        }
    }

    /// `#DIV/0!`, `#N/A`, `#NAME?` … (§5.12). Excel's set is ODF's set, plus `#GETTING_DATA`,
    /// which §5.12's own rule sends to `#NAME?` along with anything else error-shaped.
    fn error_literal(&mut self) -> Result<Expr, Refusal> {
        let start = self.at;
        self.at += 1;
        while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || matches!(c, '/' | '_'))
        {
            self.at += 1;
        }
        if matches!(self.peek(), Some('!' | '?')) {
            self.at += 1;
        }
        let name: String = self.src[start..self.at].iter().collect();
        Ok(Expr::Error(
            FormulaError::from_name(&name).unwrap_or(FormulaError::Name),
        ))
    }

    fn number(&mut self) -> Result<Expr, Refusal> {
        let start = self.at;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.at += 1;
        }
        if self.eat('.') {
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.at += 1;
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let save = self.at;
            self.at += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.at += 1;
            }
            if matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    self.at += 1;
                }
            } else {
                self.at = save;
            }
        }
        let text: String = self.src[start..self.at].iter().collect();
        match text.parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(Expr::Number(n)),
            _ => Err(Refusal::Syntax),
        }
    }

    /// An identifier: a function name, a defined name, or the letters half of an address. `.` is a
    /// word character for `_xlfn.XLOOKUP`, `_` because a defined name may start with it.
    fn word(&mut self) -> Option<String> {
        let start = self.at;
        while matches!(self.peek(), Some(c) if c.is_alphanumeric() || matches!(c, '_' | '.')) {
            self.at += 1;
        }
        let word: String = self.src[start..self.at].iter().collect();
        (!word.is_empty()).then_some(word)
    }

    // ---- references ----

    /// A whole reference, sheet prefix and all, or `None` — leaving the cursor where it was, so
    /// [`Parser::operand`] can fall back to a name.
    fn reference(&mut self) -> Result<Option<Reference>, Refusal> {
        let save = self.at;
        let sheets = self.sheet_prefix();
        let Some((start, end)) = self.reference_body() else {
            if sheets.is_some() {
                // `Data!Name` — a sheet-qualified name, which has no ODF spelling we write.
                // Restoring here would leave the `!` to be read as an operator.
                return Err(Refusal::Syntax);
            }
            self.at = save;
            return Ok(None);
        };
        // A lone `A` or `1` is a name or a number; only a range may leave an axis out.
        if end.is_none() && !start.is_cell() {
            self.at = save;
            return Ok(None);
        }
        let (first, second) = match sheets {
            Some((a, b)) => (Some(a), b),
            None => (None, None),
        };
        let cell = |sheet: Option<String>, part: Part| CellRef {
            sheet,
            sheet_absolute: false,
            col: part.col,
            row: part.row,
        };
        Ok(Some(Reference {
            source: None,
            start: cell(first, start),
            // `Sheet1:Sheet3!A1` is §4.8's cuboid: one cell on each of a span of sheets, which
            // ODF spells as a range from the first sheet to the last.
            end: match (end, second) {
                (Some(end), sheet) => Some(cell(sheet, end)),
                (None, Some(sheet)) => Some(cell(Some(sheet), start)),
                (None, None) => None,
            },
        }))
    }

    /// `Sheet1!`, `'My Sheet'!`, `Sheet1:Sheet3!` — consumed through the `!`, or nothing.
    fn sheet_prefix(&mut self) -> Option<(String, Option<String>)> {
        let save = self.at;
        let first = self.sheet_name()?;
        let second = if self.eat(':') {
            if let Some(name) = self.sheet_name() {
                Some(name)
            } else {
                self.at = save;
                return None;
            }
        } else {
            None
        };
        if !self.eat('!') {
            self.at = save;
            return None;
        }
        Some((first, second))
    }

    /// One sheet name, quoted or bare. An inner `'` is doubled on both sides of the
    /// translation, so it is undoubled here and redoubled by the serialiser.
    fn sheet_name(&mut self) -> Option<String> {
        if self.peek() != Some('\'') {
            return self.word();
        }
        let save = self.at;
        self.at += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                Some('\'') if self.at_is(1, '\'') => {
                    out.push('\'');
                    self.at += 2;
                }
                Some('\'') => {
                    self.at += 1;
                    return Some(out);
                }
                Some(c) => {
                    out.push(c);
                    self.at += 1;
                }
                None => {
                    self.at = save;
                    return None;
                }
            }
        }
    }

    /// `A1`, `$A$1`, `A1:B2`, `A:A`, `1:1` — the part after any sheet prefix.
    fn reference_body(&mut self) -> Option<(Part, Option<Part>)> {
        let start = self.reference_part()?;
        if self.peek() == Some(':') {
            let save = self.at;
            self.at += 1;
            match self.reference_part() {
                Some(end) if start.same_shape(end) => return Some((start, Some(end))),
                // `A1:SUM(…)` and `A1:A` are both something else; leave the `:` where it is
                // and let the expression fail as syntax rather than half-translating it.
                _ => self.at = save,
            }
        }
        Some((start, None))
    }

    /// One end: an optional `$` before each axis, and at least one of the two axes.
    fn reference_part(&mut self) -> Option<Part> {
        let save = self.at;
        let col_absolute = self.eat('$');
        let letters = {
            let start = self.at;
            while matches!(self.peek(), Some(c) if c.is_ascii_alphabetic()) {
                self.at += 1;
            }
            self.src[start..self.at].iter().collect::<String>()
        };
        let mark = self.at;
        let row_absolute = self.eat('$');
        let digits = {
            let start = self.at;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.at += 1;
            }
            self.src[start..self.at].iter().collect::<String>()
        };
        if digits.is_empty() {
            self.at = mark;
        }
        // `A1B` is neither an address nor an address followed by a name.
        if matches!(self.peek(), Some(c) if c.is_alphanumeric() || matches!(c, '_' | '.')) {
            self.at = save;
            return None;
        }
        let col = if letters.is_empty() {
            None
        } else {
            Some(Axis {
                index: column_index(&letters)?,
                absolute: col_absolute,
            })
        };
        let row = if digits.is_empty() {
            None
        } else {
            Some(Axis {
                index: row_index(&digits)?,
                absolute: row_absolute,
            })
        };
        if col.is_none() && row.is_none() {
            self.at = save;
            return None;
        }
        Some(Part { col, row })
    }
}

/// `A` → 0, `XFD` → 16383. `None` for letters that name no column this grid has.
fn column_index(letters: &str) -> Option<u32> {
    if letters.len() > 3 {
        return None;
    }
    let mut col: u32 = 0;
    for c in letters.bytes() {
        col = col * 26 + u32::from(c.to_ascii_uppercase() - b'A' + 1);
    }
    // Never zero: `letters` is never empty, and each one counts at least one.
    (col <= MAX_COLS).then(|| col - 1)
}

fn row_index(digits: &str) -> Option<u32> {
    if digits.starts_with('0') {
        return None;
    }
    let row: u32 = digits.parse().ok()?;
    // Never zero: no leading `0`, and digits are never empty.
    (row <= MAX_ROWS).then(|| row - 1)
}

/// The name a formula carries in ODF: Excel's name without its markers, uppercased, then renamed
/// where OpenFormula spells the function differently. `_xlfn.` marks a function newer than older
/// readers, `_xlws.` a worksheet-only one; neither is part of the name.
///
/// The renaming is the oracle's, measured name by name (`doc/xlsx-format.md` §5.1), and keeps a
/// recalculation honest: Excel's two-parameter `CEILING` is not §6.17.1's, so it becomes
/// `COM.MICROSOFT.CEILING`, as LibreOffice's import writes it.
fn function_name(word: &str) -> String {
    let mut name = word;
    for marker in ["_xlfn.", "_xlws."] {
        name = name.trim_prefix(marker);
    }
    let name = name.to_ascii_uppercase();
    if MICROSOFT.contains(&name.as_str()) {
        format!("COM.MICROSOFT.{name}")
    } else if LEGACY.contains(&name.as_str()) {
        format!("LEGACY.{name}")
    } else if let Some((_, odf)) = ODF_NAMED.iter().find(|(excel, _)| *excel == name) {
        (*odf).to_owned()
    } else {
        name
    }
}

/// Excel's functions OpenFormula has no name for, carried under LibreOffice's `COM.MICROSOFT.`
/// prefix — what the oracle's import writes, or, from `ARRAYTOTEXT` on, the name its own documents
/// use for one its import does not know (`doc/xlsx-format.md` §5.1).
const MICROSOFT: &[&str] = &[
    "CEILING",
    "FLOOR",
    "AGGREGATE",
    "BETA.DIST",
    "BETA.INV",
    "BINOM.DIST",
    "BINOM.INV",
    "CEILING.MATH",
    "CEILING.PRECISE",
    "CHISQ.DIST",
    "CHISQ.DIST.RT",
    "CHISQ.INV",
    "CHISQ.INV.RT",
    "CHISQ.TEST",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "CONCAT",
    "CONFIDENCE.NORM",
    "CONFIDENCE.T",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "DROP",
    "ENCODEURL",
    "ERF.PRECISE",
    "ERFC.PRECISE",
    "EXPAND",
    "EXPON.DIST",
    "F.DIST.RT",
    "F.INV.RT",
    "F.TEST",
    "FILTER",
    "FILTERXML",
    "FLOOR.MATH",
    "FLOOR.PRECISE",
    "FORECAST.ETS",
    "FORECAST.ETS.CONFINT",
    "FORECAST.ETS.SEASONALITY",
    "FORECAST.ETS.STAT",
    "FORECAST.LINEAR",
    "GAMMA.DIST",
    "GAMMA.INV",
    "GAMMALN.PRECISE",
    "HSTACK",
    "HYPGEOM.DIST",
    "IFS",
    "LET",
    "LOGNORM.DIST",
    "LOGNORM.INV",
    "MAXIFS",
    "MINIFS",
    "MODE.MULT",
    "MODE.SNGL",
    "NEGBINOM.DIST",
    "NORM.DIST",
    "NORM.INV",
    "NORM.S.DIST",
    "NORM.S.INV",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "PERCENTRANK.EXC",
    "PERCENTRANK.INC",
    "POISSON.DIST",
    "QUARTILE.EXC",
    "QUARTILE.INC",
    "RANDARRAY",
    "RANK.AVG",
    "RANK.EQ",
    "SEQUENCE",
    "SORT",
    "SORTBY",
    "STDEV.P",
    "STDEV.S",
    "SWITCH",
    "T.DIST",
    "T.DIST.2T",
    "T.DIST.RT",
    "T.INV",
    "T.INV.2T",
    "T.TEST",
    "TAKE",
    "TEXTAFTER",
    "TEXTBEFORE",
    "TEXTJOIN",
    "TEXTSPLIT",
    "TOCOL",
    "TOROW",
    "UNIQUE",
    "VAR.P",
    "VAR.S",
    "VSTACK",
    "WEBSERVICE",
    "WEIBULL.DIST",
    "WRAPCOLS",
    "WRAPROWS",
    "XLOOKUP",
    "XMATCH",
    "Z.TEST",
    // Unknown to the oracle's import; spelled as its own documents spell them.
    "ARRAYTOTEXT",
    "BAHTTEXT",
    "BYCOL",
    "BYROW",
    "ISO.CEILING",
    "ISOMITTED",
    "LAMBDA",
    "MAKEARRAY",
    "MAP",
    "NETWORKDAYS.INTL",
    "REDUCE",
    "SCAN",
    "WORKDAY.INTL",
];

/// Excel's pre-2010 distributions, which ODF keeps under `LEGACY.` because §6.18 gave the
/// plain name to the function their successors became.
const LEGACY: &[&str] = &[
    "CHIDIST",
    "CHIINV",
    "CHITEST",
    "FDIST",
    "FINV",
    "NORMSDIST",
    "NORMSINV",
    "TDIST",
];

/// Excel 2010's names for functions OpenFormula already had, under its own spelling.
const ODF_NAMED: &[(&str, &str)] = &[
    ("F.DIST", "FDIST"),
    ("F.INV", "FINV"),
    ("FORMULATEXT", "FORMULA"),
    ("SKEW.P", "SKEWP"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn odf(excel: &str) -> String {
        translate(excel)
            .unwrap_or_else(|e| panic!("{excel:?} refused as {}", e.label()))
            .to_string()
    }

    #[track_caller]
    fn refused(excel: &str) -> Refusal {
        translate(excel).expect_err(excel)
    }

    #[test]
    fn references_in_every_spelling() {
        assert_eq!(odf("A1"), "[.A1]");
        assert_eq!(odf("$A$1"), "[.$A$1]");
        assert_eq!(odf("$A1"), "[.$A1]");
        assert_eq!(odf("A$1"), "[.A$1]");
        assert_eq!(odf("A1:B3"), "[.A1:.B3]");
        assert_eq!(odf("XFD1048576"), "[.XFD1048576]");
    }

    #[test]
    fn a_sheet_name_changes_its_punctuation_and_nothing_else() {
        assert_eq!(odf("Data!A1"), "[Data.A1]");
        assert_eq!(odf("SUM(Data!A1:B3)"), "SUM([Data.A1:.B3])");
        assert_eq!(odf("'My Sheet'!A2"), "['My Sheet'.A2]");
        assert_eq!(odf("'O''Brien'!A3"), "['O''Brien'.A3]");
    }

    /// §4.8's cuboid: a span of sheets is a range from the first to the last.
    #[test]
    fn a_three_dimensional_reference_becomes_a_range_across_sheets() {
        assert_eq!(odf("SUM(Data:Sheet3!A1)"), "SUM([Data.A1:Sheet3.A1])");
        assert_eq!(odf("SUM(Data:Sheet3!A1:A2)"), "SUM([Data.A1:Sheet3.A2])");
    }

    #[test]
    fn a_whole_track_keeps_its_missing_axis() {
        assert_eq!(odf("SUM(Data!A:A)"), "SUM([Data.A:.A])");
        assert_eq!(odf("SUM(Data!1:1)"), "SUM([Data.1:.1])");
        assert_eq!(odf("SUM(A:A)"), "SUM([.A:.A])");
        assert_eq!(odf("SUM(1:1)"), "SUM([.1:.1])");
    }

    /// The precedence table's two surprises, which Excel shares with §5.5.
    #[test]
    fn precedence_is_the_tables_and_parentheses_a_person_wrote_survive() {
        assert_eq!(odf("-2^2"), "-2^2");
        assert_eq!(odf("(-2)^2"), "(-2)^2");
        assert_eq!(odf("2^3^2"), "2^3^2");
        assert_eq!(odf("1+2*3"), "1+2*3");
        assert_eq!(odf("(1+2)*3"), "(1+2)*3");
        assert_eq!(odf("A1%"), "[.A1]%");
        assert_eq!(odf("+A1"), "+[.A1]");
    }

    #[test]
    fn every_operator() {
        assert_eq!(odf("A1+A2"), "[.A1]+[.A2]");
        assert_eq!(odf("A1-A2"), "[.A1]-[.A2]");
        assert_eq!(odf("A1*A2"), "[.A1]*[.A2]");
        assert_eq!(odf("A1/A2"), "[.A1]/[.A2]");
        assert_eq!(odf("A1^A2"), "[.A1]^[.A2]");
        assert_eq!(odf("A3&A4"), "[.A3]&[.A4]");
        assert_eq!(odf("A1=A2"), "[.A1]=[.A2]");
        assert_eq!(odf("A1<>A2"), "[.A1]<>[.A2]");
        assert_eq!(odf("A1<=A2"), "[.A1]<=[.A2]");
        assert_eq!(odf("A1>=A2"), "[.A1]>=[.A2]");
        assert_eq!(odf("A1<A2"), "[.A1]<[.A2]");
        assert_eq!(odf("A1>A2"), "[.A1]>[.A2]");
        assert_eq!(odf("SUM(A1:C2 B1:B3)"), "SUM([.A1:.C2]![.B1:.B3])");
        assert_eq!(odf("SUM((A1:A2,C1:C2))"), "SUM([.A1:.A2]~[.C1:.C2])");
        assert_eq!(odf("AREAS((A1,B1,C1))"), "AREAS([.A1]~[.B1]~[.C1])");
        // Range, then intersection, then union, as in OpenFormula; brackets where they differ.
        assert_eq!(odf("SUM((A1,B1 C1:C2))"), "SUM([.A1]~[.B1]![.C1:.C2])");
        assert_eq!(odf("SUM(A1:B2 B2 )"), "SUM([.A1:.B2]![.B2])");
        assert_eq!(odf("SUM((A1,B1):C3)"), "SUM(([.A1]~[.B1]):[.C3])");
        assert_eq!(odf("(A1,B1) C1"), "([.A1]~[.B1])![.C1]");
    }

    #[test]
    fn separators_and_booleans() {
        assert_eq!(odf("ROUND(A1/3,2)"), "ROUND([.A1]/3;2)");
        assert_eq!(
            odf("VLOOKUP(4,A1:A5,1,FALSE)"),
            "VLOOKUP(4;[.A1:.A5];1;FALSE())"
        );
        assert_eq!(odf("TRUE"), "TRUE()");
        assert_eq!(odf("NA()"), "NA()");
        assert_eq!(odf("SUMIF(A1:A5,\">4\")"), "SUMIF([.A1:.A5];\">4\")");
    }

    #[test]
    fn strings_errors_and_names() {
        assert_eq!(odf("\"a\"&\" b\""), "\"a\"&\" b\"");
        assert_eq!(odf("\"say \"\"hi\"\"\""), "\"say \"\"hi\"\"\"");
        assert_eq!(odf("#DIV/0!"), "#DIV/0!");
        assert_eq!(odf("#N/A"), "#N/A");
        assert_eq!(odf("#REF!"), "#REF!");
        // §5.12: an error name nothing knows is still an error.
        assert_eq!(odf("#GETTING_DATA"), "#NAME?");
        assert_eq!(odf("SUM(Range)"), "SUM(Range)");
        assert_eq!(odf("Constant*2"), "Constant*2");
    }

    /// A name that looks like an address *is* an address — Excel refuses to define one, so
    /// there is no ambiguity to resolve.
    #[test]
    fn a_word_is_a_function_an_address_or_a_name_in_that_order() {
        assert_eq!(odf("LOG10"), "[.LOG10]");
        assert_eq!(odf("SUM(A1)"), "SUM([.A1])");
        assert_eq!(odf("Rate"), "Rate");
        assert_eq!(odf("_underscore"), "_underscore");
    }

    #[test]
    fn excels_markers_are_not_part_of_the_name() {
        assert_eq!(odf("_xlfn.IFNA(A1,0)"), "IFNA([.A1];0)");
        assert_eq!(odf("_xlfn.ISOWEEKNUM(A1)"), "ISOWEEKNUM([.A1])");
        assert_eq!(odf("SUM(_xlfn.SINGLE(A1:A4))"), "SUM([.A1:.A4])");
        assert_eq!(odf("@A1"), "[.A1]");
        // Without the marker it is somebody's own function, and unwrapping it would change
        // what the cell says.
        assert_eq!(odf("SINGLE(A1)"), "SINGLE([.A1])");
    }

    #[test]
    fn numbers_in_every_spelling() {
        assert_eq!(odf("0.2"), "0.2");
        assert_eq!(odf("1E+5"), "100000");
        assert_eq!(odf(".5"), "0.5");
        assert_eq!(odf("-2.5"), "-2.5");
    }

    /// A plain `A1:B2` is one reference, scanned whole; a range whose far end is computed is the
    /// operator.
    #[test]
    fn a_range_is_a_reference_where_it_can_be_and_an_operator_where_it_cannot() {
        assert_eq!(odf("A1:B2"), "[.A1:.B2]");
        assert_eq!(
            odf("SUM(H2:INDIRECT(ADDRESS(ROW()-1,COLUMN())))"),
            "SUM([.H2]:INDIRECT(ADDRESS(ROW()-1;COLUMN())))"
        );
    }

    #[test]
    fn an_inline_array_swaps_its_separators() {
        assert_eq!(odf("SUM({1,2;3,4})"), "SUM({1;2|3;4})");
        assert_eq!(
            odf("COUNTIF(A1:A9,{\"a\",\"b\"})*{ -1.5 ; +2 }"),
            "COUNTIF([.A1:.A9];{\"a\";\"b\"})*{-1.5|2}"
        );
        assert_eq!(odf("AND({true,FALSE})"), "AND({TRUE;FALSE})");
        assert_eq!(refused("{1,2;3}"), Refusal::Syntax);
    }

    #[test]
    fn an_omitted_parameter_is_present_and_empty() {
        assert_eq!(odf("OFFSET(A1,1,,2)"), "OFFSET([.A1];1;;2)");
    }

    #[test]
    fn every_refusal_is_a_class_with_a_name() {
        assert_eq!(refused("SUM({1,#N/A})"), Refusal::InlineArray);
        assert_eq!(refused("SUM({1,A1})"), Refusal::InlineArray);
        assert_eq!(refused("SUM(Sales[Amount])"), Refusal::StructuredReference);
        assert_eq!(
            refused("Sales[[#This Row],[Amount]]*0.2"),
            Refusal::StructuredReference
        );
        // `'` escapes a bracket in a column's name, which then neither opens nor closes.
        assert_eq!(refused("Sales[It'[s]"), Refusal::StructuredReference);
        assert_eq!(refused("Sales[A']B]+1"), Refusal::StructuredReference);
        assert_eq!(refused("[1]Sheet1!$A$1"), Refusal::ExternalLink);
        assert_eq!(refused("SUM([1]Sheet1!$A$1:$A$3)"), Refusal::ExternalLink);
        assert_eq!(refused("[1]!ExternalName"), Refusal::ExternalLink);
        assert_eq!(refused(""), Refusal::Syntax);
        assert_eq!(refused("A1+"), Refusal::Syntax);
        assert_eq!(refused("SUM(A1"), Refusal::Syntax);
    }

    /// Only two classes are a `Dropped` kind: the rest are expressions ODF could hold.
    #[test]
    fn a_formula_too_deep_to_walk_is_refused_rather_than_a_crash() {
        // On the stack a shell's main thread has, as the core's own test runs.
        std::thread::Builder::new()
            .stack_size(8 << 20)
            .spawn(|| {
                let n = 100_000;
                for deep in [
                    format!("{}1{}", "(".repeat(n), ")".repeat(n)),
                    format!("{}1{}", "ABS(".repeat(n), ")".repeat(n)),
                    format!("{}1", "-".repeat(n)),
                    format!("{}A1", "@".repeat(n)),
                    vec!["1"; n].join("+"),
                    format!("1{}", "%".repeat(n)),
                ] {
                    assert_eq!(translate(&deep).err(), Some(Refusal::Syntax));
                }
                let at_the_limit =
                    format!("{}1{}", "ABS(".repeat(MAX_NESTING), ")".repeat(MAX_NESTING));
                assert!(translate(&at_the_limit).is_ok());
            })
            .unwrap()
            .join()
            .expect("did not crash");
    }

    #[test]
    fn a_refusal_counts_as_a_dropped_construct_only_where_one_applies() {
        assert_eq!(
            Refusal::StructuredReference.dropped(),
            Some(Dropped::StructuredReference)
        );
        assert_eq!(Refusal::ExternalLink.dropped(), Some(Dropped::ExternalLink));
        assert_eq!(Refusal::InlineArray.dropped(), None);
        assert_eq!(Refusal::Syntax.dropped(), None);
    }

    /// The property the whole file is under: what comes out is something the ODF parser
    /// accepts, and re-parsing it changes nothing.
    #[test]
    fn everything_translated_is_a_formula_our_own_parser_produces() {
        for excel in [
            "A1+A2",
            "SUM(Data!A1:B3)",
            "-2^2",
            "(-2)^2",
            "2^3^2",
            "IF(A1>1,\"yes\",\"no\")",
            "'O''Brien'!A3",
            "SUM(Data:Sheet3!A1)",
            "A1%",
            "SUM(A:A)",
            "TRUE",
            "#DIV/0!",
            "ROUND(A1/3,2)",
            "OFFSET(A1,1,,2)",
        ] {
            let ours = odf(excel);
            let reparsed = grind_sheet::formula::parse::parse(&ours)
                .unwrap_or_else(|e| panic!("{excel:?} → {ours:?}, which will not parse: {e:?}"));
            assert_eq!(reparsed.to_string(), ours, "{excel}");
        }
    }

    /// Which functions a translated formula names is `funcs::used`'s question, asked of the
    /// text this file produced — one walker over the AST rather than a second one here.
    #[test]
    fn a_function_odf_names_otherwise_gets_the_name_the_oracle_writes() {
        // `doc/xlsx-format.md` §5.1, measured: Excel's two-parameter CEILING and FLOOR are
        // not §6.17's, and LibreOffice imports them under the names that mean Excel's.
        assert_eq!(odf("CEILING(A1,2)"), "COM.MICROSOFT.CEILING([.A1];2)");
        assert_eq!(odf("FLOOR(A1,2)"), "COM.MICROSOFT.FLOOR([.A1];2)");
        // Excel's own functions, ODF has none of.
        assert_eq!(
            odf("_xlfn.XLOOKUP(3,A1:A4,B1:B4)"),
            "COM.MICROSOFT.XLOOKUP(3;[.A1:.A4];[.B1:.B4])"
        );
        assert_eq!(
            odf("_xlfn.CONCAT(B1,B2)"),
            "COM.MICROSOFT.CONCAT([.B1];[.B2])"
        );
        assert_eq!(
            odf("_xlfn.STDEV.S(A1:A4)"),
            "COM.MICROSOFT.STDEV.S([.A1:.A4])"
        );
        assert_eq!(
            odf("_xlfn._xlws.SORT(A1:A4)"),
            "COM.MICROSOFT.SORT([.A1:.A4])"
        );
        // The old distributions, which ODF keeps under a prefix of their own …
        assert_eq!(odf("NORMSDIST(1)"), "LEGACY.NORMSDIST(1)");
        assert_eq!(odf("TDIST(1,2,1)"), "LEGACY.TDIST(1;2;1)");
        // … and the new ones whose meaning ODF already has under another name.
        assert_eq!(odf("_xlfn.F.DIST(1,2,3,TRUE)"), "FDIST(1;2;3;TRUE())");
        assert_eq!(odf("_xlfn.SKEW.P(A1:A4)"), "SKEWP([.A1:.A4])");
        assert_eq!(odf("_xlfn.FORMULATEXT(A1)"), "FORMULA([.A1])");
        // Lower case is still the same name.
        assert_eq!(odf("ceiling(A1,2)"), "COM.MICROSOFT.CEILING([.A1];2)");
        // A name the two agree on stays as it is.
        assert_eq!(odf("ROUND(A1,2)"), "ROUND([.A1];2)");
        assert_eq!(odf("TINV(0.5,2)"), "TINV(0.5;2)");
    }

    #[test]
    fn the_functions_a_translated_formula_names_are_the_cores_answer() {
        let ours = odf("SUM(ABS(A1),MAX(B1:B2))");
        assert_eq!(
            grind_sheet::formula::funcs::used(&ours),
            Some(vec!["SUM".to_owned(), "ABS".to_owned(), "MAX".to_owned()])
        );
    }

    #[test]
    fn every_refusal_has_its_own_label() {
        let all = [
            Refusal::Array,
            Refusal::InlineArray,
            Refusal::StructuredReference,
            Refusal::ExternalLink,
            Refusal::Syntax,
            Refusal::SheetLocalName,
        ];
        let labels: std::collections::BTreeSet<_> = all.iter().map(|r| r.label()).collect();
        assert_eq!(labels.len(), all.len());
        assert!(
            labels.iter().all(|l| l.contains(' ') || l.len() > 5),
            "{labels:?}"
        );
        assert_eq!(Refusal::Syntax.label(), "unreadable expression");
    }

    #[test]
    fn a_range_joins_two_ends_of_one_shape() {
        for mixed in ["A1:B", "A:B1", "1:B", "A:1", "1:A1", "A1:1"] {
            assert!(
                !matches!(translate(mixed), Ok(Expr::Ref(_))),
                "{mixed} is no one reference"
            );
        }
        assert!(matches!(translate("A1:B2"), Ok(Expr::Ref(_))));
    }

    #[test]
    fn only_space_between_operands_intersects() {
        assert_eq!(refused(r#""a"B1"#), Refusal::Syntax);
        assert_eq!(odf("A1:B2 B1:C3"), "[.A1:.B2]![.B1:.C3]");
    }

    #[test]
    fn nesting_is_counted_down_again() {
        let args = vec!["(1)"; MAX_NESTING * 2].join(",");
        assert!(translate(&format!("SUM({args})")).is_ok());
        let nested = |n| format!("{}1{}", "(".repeat(n), ")".repeat(n));
        assert!(translate(&nested(MAX_NESTING)).is_ok());
        assert_eq!(refused(&nested(MAX_NESTING + 1)), Refusal::Syntax);
    }

    /// An operand's depth counts toward the depth a chain of operators may reach.
    #[test]
    fn every_operand_brings_its_depth_to_a_chain() {
        for lhs in ["-1", "(1)", "SUM(1)", "(A1,B1)", "1%"] {
            let chain = |n: usize| format!("{lhs}{}", "+1".repeat(n));
            assert!(translate(&chain(MAX_DEPTH - 2)).is_ok(), "{lhs}");
            assert_eq!(refused(&chain(MAX_DEPTH - 1)), Refusal::Syntax, "{lhs}");
        }
    }

    #[test]
    fn what_no_operand_starts_with_is_refused() {
        assert_eq!(refused("²"), Refusal::Syntax);
        assert_eq!(refused("!A1"), Refusal::Syntax);
        assert_eq!(refused("1e999"), Refusal::Syntax);
        assert_eq!(odf("XFE1"), "XFE1", "past the last column is a name");
        assert_eq!(odf("XFD1"), "[.XFD1]");
        assert_eq!(odf("A1048576"), "[.A1048576]");
        assert_ne!(
            translate("A1048577").map(|e| e.to_string()),
            Ok("[.A1048577]".into())
        );
    }

    #[test]
    fn a_doubled_quote_anywhere_in_a_sheet_name_is_one() {
        assert_eq!(odf("'Mr O''Brien'!A3"), "['Mr O''Brien'.A3]");
        assert_eq!(odf("'It''s'!A1"), "['It''s'.A1]");
    }
}
