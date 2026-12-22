// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Display form — the formula a person types — and the canonical one a document stores.
//!
//! A document stores `of:=SUM([.B2:.B4])`; a formula bar shows `=SUM(B2:B4)`. Only the brackets
//! around references differ; separators, function names and operators are ODF's, with no
//! translation from another spreadsheet's syntax.
//!
//! * [`to_display`] parses and re-serialises through `serialize::Bare`.
//! * [`from_display`] scans for reference-shaped runs, re-brackets them, and hands the result to
//!   the lexer and parser to validate, so there is no second grammar.
//! * [`spans`] is that scanner exposed in byte ranges, so the editor's colouring and the commit
//!   agree on what a reference is.
//!
//! ## Disambiguation
//!
//! Unbracketed, a reference and a name are the same shape. The scanner's rules, in order:
//!
//! * an identifier followed by `(` is a function, so `LOG10(` is a call;
//! * a cell-shaped identifier is a reference, so a bare `LOG10` is a cell (Excel's resolution;
//!   [`crate::App::set_name`] refuses cell-shaped names);
//! * a letters-only or digits-only run is a reference only in a range (`B:B`, `2:2`) or with a
//!   sheet (`Data.B`), so `SALES` is a name;
//! * any other bare identifier is a name, passed through;
//! * bare `TRUE`/`FALSE` become `TRUE()`/`FALSE()` (§6.15), except inside an inline array;
//! * an already-bracketed `[…]` is passed through verbatim — an external reference, or the range
//!   operator over two references (`[Sheet2.C22]:[.C33]`, whose second end does not inherit the
//!   sheet).
//!
//! Function names keep the case they were typed in (§5.6 makes them case-insensitive). An unquoted
//! sheet name that does not start with a letter cannot be spelled: `2024.A1` reads as a number, so
//! write `'2024'.A1`; the canonical printer quotes such names.

use std::fmt;
use std::ops::Range;

use crate::a1;

use super::lex::{Reference, SyntaxError};
use super::parse::{Expr, Shape, parse, parse_spanned};
use super::serialize::Bare;

/// What a scanned run of display-form text is. Operators, separators, parentheses and whitespace
/// are the gaps between runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// A reference, bracketed or not (§5.8).
    Ref,
    /// An identifier immediately followed by `(` (§5.6).
    Func,
    /// A named expression (§5.11).
    Name,
    /// A bare `TRUE` or `FALSE`, which canonical form spells as a call.
    Bool,
    /// A string literal, quotes included (§5.4).
    Text,
    /// A constant error, `#N/A` and friends (§5.12).
    Error,
    Number,
}

/// One scanned run, as a **byte** range into the text that was scanned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

/// A display-form formula that will not convert, and **where** — a byte offset into the
/// text, so an editor can put the caret on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayError {
    pub message: String,
    /// Byte offset into the display text.
    pub at: usize,
}

impl fmt::Display for DisplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.message, self.at)
    }
}

impl std::error::Error for DisplayError {}

/// Canonical → display form: `of:=SUM([.B2:.B4])` → `=SUM(B2:B4)`.
///
/// The leading `=` is part of the answer, because that is what a formula bar shows and what
/// [`from_display`] accepts back.
pub fn to_display(canonical: &str) -> Result<String, SyntaxError> {
    Ok(format!("={}", Bare(&parse(canonical)?)))
}

/// One reference in display form — `B2`, `Data.B2:C9`, `$A$1` — through the same printer as a
/// whole formula.
#[must_use]
pub fn reference_text(reference: &Reference) -> String {
    Bare(&Expr::Ref(reference.clone())).to_string()
}

/// What somebody typed into a cell, as the input [`crate::App::enter`] takes: a formula converted
/// from display syntax by [`from_display`], anything else untouched, since what `12`, `'12` and
/// `TRUE` mean is `App::enter`'s rule.
///
/// A formula that will not parse is an `Err` saying where, and must not be stored: the edit stays
/// open with the caret on the problem. Every shell's Enter comes through here, as does
/// [`crate::App::replace`].
pub fn to_input(text: &str) -> Result<String, DisplayError> {
    if text.starts_with('=') {
        from_display(text)
    } else {
        Ok(text.to_owned())
    }
}

/// Display form → canonical: `=SUM(B2:B4)` → `=SUM([.B2:.B4])`, validated by the lexer and parser.
pub fn from_display(text: &str) -> Result<String, DisplayError> {
    let canonical = Canonical::of(text)?;
    let expr = parse(&canonical.out).map_err(|e| canonical.error(text, e))?;
    Ok(format!("={expr}"))
}

/// A display-form formula laid over several lines for reading — `serialize::pretty`
/// behind its `=`. Still one formula: [`from_display`] reads it back to the same tree, so a
/// workbench can trace the laid-out text itself and give every line its own answer
/// ([`super::trace::Trace::by_line`]).
pub fn pretty(text: &str, width: usize) -> Result<String, DisplayError> {
    let (expr, _) = parse_display(text)?;
    Ok(format!("={}", super::serialize::pretty(&expr, width)))
}

/// A display-form formula parsed, with every node's **byte** range in `text` — the
/// workbench's tree (`doc/formula-workbench.md` §3.1), and [`from_display`]'s one pass with
/// the shape kept.
///
/// A node whose text was respelled on the way in (`b2` → `[.B2]`, `TRUE` → `TRUE()`)
/// covers exactly the run it was spelled as, so selecting a node selects what was typed.
pub fn parse_display(text: &str) -> Result<(Expr, Shape), DisplayError> {
    let canonical = Canonical::of(text)?;
    let (expr, shape) = parse_spanned(&canonical.out).map_err(|e| canonical.error(text, e))?;
    Ok((expr, canonical.shape(&shape, text.len())))
}

/// Display text rebracketed into canonical form, with where each `char` of it came from.
struct Canonical {
    out: String,
    /// One source byte offset per char of `out` — a formula is short and a lookup table is
    /// shorter than an interval map.
    origin: Vec<usize>,
    /// Where the source run each char of `out` came from *ends*: the char's own end when
    /// it was copied, the whole run's when it was respelled.
    origin_end: Vec<usize>,
}

impl Canonical {
    fn of(text: &str) -> Result<Self, DisplayError> {
        // The intro is stripped rather than copied, so the offsets the parser reports are
        // offsets into what this function assembled and `origin` can map them straight back.
        let body_start = usize::from(text.starts_with('='));
        let mut c = Canonical {
            out: String::new(),
            origin: Vec::new(),
            origin_end: Vec::new(),
        };
        let mut cursor = body_start;
        // Inside an inline array a logical value stays bare, as LibreOffice reads it there.
        let mut braces = 0usize;
        for span in spans(text) {
            if span.range.end <= body_start {
                continue;
            }
            let gap = &text[cursor..span.range.start];
            for brace in gap.chars() {
                match brace {
                    '{' => braces += 1,
                    '}' => braces = braces.saturating_sub(1),
                    _ => {}
                }
            }
            c.emit(gap, cursor, None);
            let source = &text[span.range.clone()];
            let at = span.range.start;
            let respelled = Some(span.range.end);
            match span.kind {
                // Already bracketed: an external-source reference, left exactly as it stands.
                TokenKind::Ref if source.starts_with('[') => c.emit(source, at, None),
                TokenKind::Ref => {
                    let reference = a1::parse(source).map_err(|e| DisplayError {
                        message: e.to_string(),
                        at,
                    })?;
                    c.emit(&reference.to_string(), at, respelled);
                }
                TokenKind::Bool if braces > 0 => c.emit(&source.to_uppercase(), at, respelled),
                TokenKind::Bool => {
                    c.emit(&format!("{}()", source.to_uppercase()), at, respelled);
                }
                _ => c.emit(source, at, None),
            }
            cursor = span.range.end;
        }
        c.emit(&text[cursor..], cursor, None);
        Ok(c)
    }

    /// Append `text`, recording where each char came from.
    ///
    /// `respelled` is the end of the source run when the chars do not line up with it: a
    /// rewritten run (`b2` → `.B2`) has no per-char correspondence, so every char of it
    /// points at the whole run.
    fn emit(&mut self, text: &str, src: usize, respelled: Option<usize>) {
        for (i, c) in text.char_indices() {
            if let Some(end) = respelled {
                self.origin.push(src);
                self.origin_end.push(end);
            } else {
                self.origin.push(src + i);
                self.origin_end.push(src + i + c.len_utf8());
            }
            self.out.push(c);
        }
    }

    fn error(&self, text: &str, e: SyntaxError) -> DisplayError {
        DisplayError {
            message: e.message,
            // `at` is a char offset into `out`; past the end means "at the end of the input".
            at: self.origin.get(e.at).copied().unwrap_or(text.len()),
        }
    }

    /// A shape in chars of `out` → the same shape in bytes of the display text.
    fn shape(&self, shape: &Shape, length: usize) -> Shape {
        let start = self
            .origin
            .get(shape.range.start)
            .copied()
            .unwrap_or(length);
        let range = if shape.range.is_empty() {
            start..start
        } else {
            start..self.origin_end[shape.range.end - 1]
        };
        Shape {
            range,
            children: shape
                .children
                .iter()
                .map(|child| self.shape(child, length))
                .collect(),
        }
    }
}

/// Whether a bare word in display form would be read back as a reference rather than the name it
/// is — the `LOG10` collision from the other side. A foreign document may declare a cell-shaped
/// name (`tax1`), so anything substituting a name into display form must ask this first, as
/// `view::Names` does.
#[must_use]
pub(crate) fn reads_as_reference(word: &str) -> bool {
    matches!(
        spans(word).as_slice(),
        [span] if span.kind == TokenKind::Ref && span.range == (0..word.len())
    )
}

/// Scan display-form text into the runs that mean something, in byte ranges. Total: a half-typed
/// formula scans, and anything unrecognised is a gap.
#[must_use]
pub fn spans(text: &str) -> Vec<Span> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        let start = i;
        match c {
            '"' => {
                i = quoted(&chars, i, '"');
                out.push(span(&chars, text, start, i, TokenKind::Text));
            }
            // §5.4's sibling: a `'…'` outside a reference is part of a `$$'name'`. Skipped
            // whole so that nothing inside it is scanned as a reference.
            '\'' => {
                i = match scan_ref(&chars, i) {
                    Some(end) => {
                        out.push(span(&chars, text, start, end, TokenKind::Ref));
                        end
                    }
                    None => quoted(&chars, i, '\''),
                };
            }
            '[' => {
                i = bracketed(&chars, i);
                out.push(span(&chars, text, start, i, TokenKind::Ref));
            }
            '#' => {
                i += 1;
                while matches!(chars.get(i), Some((_, c)) if c.is_ascii_alphanumeric() || *c == '/' || *c == '_')
                {
                    i += 1;
                }
                if matches!(chars.get(i), Some((_, '!' | '?'))) {
                    i += 1;
                }
                out.push(span(&chars, text, start, i, TokenKind::Error));
            }
            _ if is_name_start(c) => {
                // A function name is the one thing decided before anything else, because
                // `LOG10(` is a call and `LOG10` alone is a cell.
                let ident = dotted_ident(&chars, i);
                if matches!(chars.get(ident), Some((_, '('))) {
                    out.push(span(&chars, text, start, ident, TokenKind::Func));
                    i = ident;
                } else if let Some(end) =
                    scan_ref(&chars, i).filter(|end| !past_the_sheet(&chars[start..*end]))
                {
                    out.push(span(&chars, text, start, end, TokenKind::Ref));
                    i = end;
                } else {
                    let end = plain_ident(&chars, i);
                    let word: String = chars[start..end].iter().map(|(_, c)| *c).collect();
                    let kind = if word.eq_ignore_ascii_case("TRUE")
                        || word.eq_ignore_ascii_case("FALSE")
                    {
                        TokenKind::Bool
                    } else {
                        TokenKind::Name
                    };
                    out.push(span(&chars, text, start, end, kind));
                    i = end;
                }
            }
            '$' | '0'..='9' | '.' => {
                // `$A$1`, `$Data.$A$1` and the whole-row form `2:2` all start here; so does
                // an ordinary number, and only trying tells them apart.
                match scan_ref(&chars, i) {
                    Some(end) => {
                        out.push(span(&chars, text, start, end, TokenKind::Ref));
                        i = end;
                    }
                    None if c == '$' => i += 1,
                    None => {
                        i = number(&chars, i);
                        out.push(span(&chars, text, start, i, TokenKind::Number));
                    }
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// Whether a word is spelled like a cell but past the last column or row, which makes it a name
/// (`doc/ods-format.md` §4.8): `RATE2026`. Row 0 is no name but a slip, left to the parser's error.
fn past_the_sheet(word: &[(usize, char)]) -> bool {
    let word: String = word.iter().map(|(_, c)| *c).collect();
    word.chars().all(char::is_alphanumeric)
        && a1::parse(&word).map_or_else(
            |_| word.contains(|c: char| matches!(c, '1'..='9')),
            |reference| !reference.start.on_a_sheet(),
        )
}

fn span(chars: &[(usize, char)], text: &str, from: usize, to: usize, kind: TokenKind) -> Span {
    let byte = |i: usize| chars.get(i).map_or(text.len(), |(b, _)| *b);
    Span {
        range: byte(from)..byte(to),
        kind,
    }
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

/// A `FunctionName` — dots included, which is what makes `COM.MICROSOFT.CUBEMEMBER` one
/// token (§5.7).
fn dotted_ident(chars: &[(usize, char)], mut i: usize) -> usize {
    while matches!(chars.get(i), Some((_, c)) if c.is_alphanumeric() || *c == '_' || *c == '.') {
        i += 1;
    }
    i
}

/// Whether a sheet name can be written unquoted in display form: what [`scan_end`] reads as one.
pub(crate) fn is_plain_sheet_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(is_name_start) && chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// An `Identifier` (§5.11): no dots, so a sheet name stops at the separator.
fn plain_ident(chars: &[(usize, char)], mut i: usize) -> usize {
    while matches!(chars.get(i), Some((_, c)) if c.is_alphanumeric() || *c == '_') {
        i += 1;
    }
    i
}

/// Past the closing `quote`, a doubled one being a literal (§5.2, §5.4).
fn quoted(chars: &[(usize, char)], mut i: usize, quote: char) -> usize {
    i += 1;
    while i < chars.len() {
        if chars[i].1 == quote {
            if matches!(chars.get(i + 1), Some((_, c)) if *c == quote) {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    i
}

/// Past the `]` closing a bracketed reference, quoted names and IRIs skipped whole.
fn bracketed(chars: &[(usize, char)], mut i: usize) -> usize {
    while i < chars.len() {
        match chars[i].1 {
            ']' => return i + 1,
            '\'' => i = quoted(chars, i, '\''),
            _ => i += 1,
        }
    }
    i
}

/// §5.3 Constant Number, so that `1.5e-3` is one run and `1:3` is not a number at all.
fn number(chars: &[(usize, char)], mut i: usize) -> usize {
    while matches!(chars.get(i), Some((_, c)) if c.is_ascii_digit()) {
        i += 1;
    }
    if matches!(chars.get(i), Some((_, '.'))) {
        i += 1;
        while matches!(chars.get(i), Some((_, c)) if c.is_ascii_digit()) {
            i += 1;
        }
    }
    if matches!(chars.get(i), Some((_, 'e' | 'E'))) {
        let mut j = i + 1;
        if matches!(chars.get(j), Some((_, '+' | '-'))) {
            j += 1;
        }
        if matches!(chars.get(j), Some((_, c)) if c.is_ascii_digit()) {
            i = j;
            while matches!(chars.get(i), Some((_, c)) if c.is_ascii_digit()) {
                i += 1;
            }
        }
    }
    i
}

/// Where a reference starting at `i` ends, if one does.
///
/// A single end has to be *complete* — both axes, or a sheet — because a bare `SALES` is a
/// name. Inside a range either end may be half open, which is what `B:B` and `2:2` are.
fn scan_ref(chars: &[(usize, char)], i: usize) -> Option<usize> {
    let (first, complete) = scan_end(chars, i)?;
    let mut end = complete.then_some(first).filter(|e| ends_here(chars, *e));
    if matches!(chars.get(first), Some((_, ':')))
        && let Some((second, _)) = scan_end(chars, first + 1)
        && ends_here(chars, second)
    {
        end = Some(second);
    }
    end
}

/// Whether a reference really stops at `i`. `A1B` and `A1.x` are not references; and
/// `$O6:CHOOSE(…)` is `$O6` followed by a range operator and a call, not a range.
fn ends_here(chars: &[(usize, char)], i: usize) -> bool {
    !matches!(chars.get(i), Some((_, c))
        if c.is_alphanumeric() || *c == '_' || *c == '.' || *c == '(')
}

/// One end of a reference: `('$'? SheetName '.')? '$'? Column? '$'? Row?`.
///
/// Returns where it ends and whether it stands on its own — both axes, or a sheet to
/// qualify a whole column.
fn scan_end(chars: &[(usize, char)], start: usize) -> Option<(usize, bool)> {
    let mut i = start;
    let mut sheet = false;

    // The sheet locator is only taken when the `.` is actually there; otherwise `$A$1`'s
    // first `$` would be eaten as the sheet-absolute marker and the column would lose it.
    let j = i + usize::from(matches!(chars.get(i), Some((_, '$'))));
    let name_end = match chars.get(j) {
        Some((_, '\'')) => Some(quoted(chars, j, '\'')),
        // An unquoted sheet name must start with a letter (see the module docs).
        Some((_, c)) if is_name_start(*c) => Some(plain_ident(chars, j)),
        _ => None,
    };
    if let Some(name_end) = name_end
        && matches!(chars.get(name_end), Some((_, '.')))
    {
        sheet = true;
        i = name_end + 1;
    }

    if matches!(chars.get(i), Some((_, '$'))) {
        i += 1;
    }
    let letters = i;
    while matches!(chars.get(i), Some((_, c)) if c.is_ascii_alphabetic()) {
        i += 1;
    }
    let has_col = i > letters;
    let digits_marker = i;
    if matches!(chars.get(i), Some((_, '$'))) {
        i += 1;
    }
    let digits = i;
    while matches!(chars.get(i), Some((_, c)) if c.is_ascii_digit()) {
        i += 1;
    }
    let has_row = i > digits;
    if !has_row {
        // A `$` with no row behind it belongs to whatever comes next, not to this end.
        i = digits_marker;
    }
    if !has_col && !has_row {
        return None;
    }
    Some((i, (has_col && has_row) || sheet))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name spelled like a cell stays a name in display form, so a trace of `=S2` reads the
    /// name `S2` exactly as evaluating it does.
    #[test]
    fn a_cell_shaped_name_is_quoted_in_display_form() {
        assert_eq!(to_display("=S2").unwrap(), "=$$'S2'");
        assert_eq!(to_display("=SUM(S2:S3)").unwrap(), "=SUM($$'S2':$$'S3')");
        assert_eq!(from_display("=$$'S2'").unwrap(), "=S2");
        assert_eq!(to_display("=Total").unwrap(), "=Total");
    }

    /// No sheet has the column `RATE` or the row 1048577, so a word that names one is a name.
    #[test]
    fn a_word_past_the_sheets_end_is_a_name() {
        for name in [
            "RATE2026",
            "XFE1",
            "A1048577",
            "abcd12",
            "Quarterly2",
            "A99999999999",
        ] {
            assert_eq!(
                from_display(&format!("={name}*2")).unwrap(),
                format!("={name}*2")
            );
            assert_eq!(there_and_back(&format!("={name}")), format!("={name}"));
        }
        assert_eq!(to_display("=RATE2026").unwrap(), "=RATE2026");
        for (cell, canonical) in [("XFD1", "=[.XFD1]"), ("A1048576", "=[.A1048576]")] {
            assert_eq!(from_display(&format!("={cell}")).unwrap(), canonical);
        }
        assert!(from_display("=A0").is_err());
        // A reference a file has past the end stays one.
        for reference in ["=[.XFE1]", "=[.A1048577]", "=[.$XFE$1]", "=[Data.XFE1]"] {
            assert_eq!(there_and_back(reference), reference);
        }
    }

    #[test]
    fn typed_input_is_a_formula_converted_or_anything_else_untouched() {
        assert_eq!(to_input("=SUM(B2:B4)").unwrap(), "=SUM([.B2:.B4])");
        assert_eq!(to_input("12").unwrap(), "12");
        assert_eq!(to_input("'=not a formula").unwrap(), "'=not a formula");
        assert_eq!(to_input("").unwrap(), "");
    }

    /// A formula that will not parse comes back as an error with a place to put the caret,
    /// rather than being stored as a string that looks like a formula and is not one.
    #[test]
    fn typed_input_that_will_not_parse_says_where() {
        let error = to_input("=SUM(B2").unwrap_err();
        assert!(error.at <= "=SUM(B2".len(), "{error:?}");
        assert!(!error.message.is_empty(), "the error says nothing");
    }

    fn there_and_back(canonical: &str) -> String {
        let display = to_display(canonical).expect(canonical);
        from_display(&display).expect(&display)
    }

    #[test]
    fn a_reference_loses_its_brackets_and_gets_them_back() {
        for (canonical, display) in [
            ("=[.B2]", "=B2"),
            ("=SUM([.B2:.B4])", "=SUM(B2:B4)"),
            ("=[$Data.$A$1]", "=$Data.$A$1"),
            ("=[.B:.B]", "=B:B"),
            ("=[.1:.3]", "=1:3"),
            ("=['Q3 Actuals'.A1:.C9]", "='Q3 Actuals'.A1:C9"),
            ("=[Sheet1.A1:Sheet3.B2]", "=Sheet1.A1:Sheet3.B2"),
        ] {
            assert_eq!(to_display(canonical).expect(canonical), display);
            assert_eq!(from_display(display).expect(display), canonical);
        }
    }

    #[test]
    fn an_external_reference_keeps_its_brackets_in_both_directions() {
        // Nothing evaluates one and the syntax has no bare spelling for `'…'#`.
        let canonical = "=['file:///tmp/other.ods'#Sheet1.A1]";
        assert_eq!(to_display(canonical).unwrap(), canonical);
        assert_eq!(there_and_back(canonical), canonical);
    }

    #[test]
    fn a_function_is_told_from_a_cell_by_the_parenthesis() {
        // Excel's exact collision: LOG10 is a function and a cell address.
        assert_eq!(from_display("=LOG10(2)").unwrap(), "=LOG10(2)");
        assert_eq!(from_display("=LOG10").unwrap(), "=[.LOG10]");
        assert_eq!(
            from_display("=COM.MICROSOFT.X(1)").unwrap(),
            "=COM.MICROSOFT.X(1)"
        );
    }

    #[test]
    fn a_bare_word_that_is_not_cell_shaped_stays_a_name() {
        assert_eq!(from_display("=SUM(SALES)").unwrap(), "=SUM(SALES)");
        assert_eq!(from_display("=$$'year end'").unwrap(), "=$$'year end'");
        // The quoted part of a `$$'…'` is skipped whole, so nothing inside it is scanned.
        assert_eq!(from_display("=$$'A1 and B2'").unwrap(), "=$$'A1 and B2'");
    }

    #[test]
    fn a_pointed_reference_prints_the_way_it_would_be_typed() {
        use crate::Pos;
        let one = a1::reference(None, Pos::new(1, 1), Pos::new(1, 1));
        assert_eq!(reference_text(&one), "B2");
        let range = a1::reference(None, Pos::new(1, 1), Pos::new(3, 1));
        assert_eq!(reference_text(&range), "B2:B4");
        let elsewhere = a1::reference(Some("Data"), Pos::new(0, 0), Pos::new(8, 2));
        assert_eq!(reference_text(&elsewhere), "$Data.A1:C9");
        // And what it prints is what the scanner reads back.
        for reference in [one, range, elsewhere] {
            let text = reference_text(&reference);
            assert_eq!(
                from_display(&format!("=SUM({text})")).expect(&text),
                format!("=SUM({reference})")
            );
        }
    }

    #[test]
    fn a_range_operator_between_two_references_keeps_its_brackets() {
        // Not the same expression as `[Sheet2.C22:.C33]`, and display form cannot tell them
        // apart — so this one is shown as it is stored.
        let canonical = "=AND([Sheet2.C22]:[.C33])";
        assert_eq!(to_display(canonical).unwrap(), canonical);
        assert_eq!(there_and_back(canonical), canonical);
        // A range whose second end is a call is the same story.
        let canonical = "=SUM([.$O6]:CHOOSE([.$H$2];[.$P6]))";
        assert_eq!(there_and_back(canonical), canonical);
    }

    #[test]
    fn lower_case_is_folded_the_way_the_command_line_folds_it() {
        assert_eq!(from_display("=sum(b2:b4)").unwrap(), "=sum([.B2:.B4])");
        assert_eq!(from_display("=data.b2").unwrap(), "=[data.B2]");
    }

    #[test]
    fn bare_logicals_become_the_functions_they_are() {
        // §6.15.9, §6.15.2: TRUE and FALSE are functions, and every other spreadsheet lets
        // you type them without the parentheses.
        assert_eq!(from_display("=TRUE").unwrap(), "=TRUE()");
        assert_eq!(
            from_display("=IF(A1;true;FALSE)").unwrap(),
            "=IF([.A1];TRUE();FALSE())"
        );
        // Inside an inline array they stay bare, as LibreOffice writes and reads them there.
        let typed = "=AND({true;FALSE|\"{\";TRUE})+TRUE";
        assert_eq!(
            from_display(typed).unwrap(),
            "=AND({TRUE;FALSE|\"{\";TRUE})+TRUE()"
        );
        assert_eq!(
            to_display("=AND({TRUE;FALSE})").unwrap(),
            "=AND({TRUE;FALSE})"
        );
    }

    #[test]
    fn an_inline_array_keeps_its_separators() {
        assert_eq!(
            from_display("=SUM(COUNTIF(A1:A4;{\">1\";\">3\"|-1;2.5}))").unwrap(),
            "=SUM(COUNTIF([.A1:.A4];{\">1\";\">3\"|-1;2.5}))"
        );
        assert_eq!(
            to_display("of:=VLOOKUP([.B1];{1;\"low\"|10;\"high\"};2)").unwrap(),
            "=VLOOKUP(B1;{1;\"low\"|10;\"high\"};2)"
        );
    }

    #[test]
    fn text_and_numbers_are_not_scanned_for_references() {
        assert_eq!(from_display("=\"A1 is B2\"").unwrap(), "=\"A1 is B2\"");
        assert_eq!(from_display("=1.5e-3+2").unwrap(), "=0.0015+2");
        assert_eq!(from_display("=A1&\"x\"").unwrap(), "=[.A1]&\"x\"");
    }

    #[test]
    fn an_error_constant_survives() {
        assert_eq!(from_display("=IF(A1;#N/A;1)").unwrap(), "=IF([.A1];#N/A;1)");
    }

    #[test]
    fn what_will_not_parse_says_where() {
        // §5.6 allows an empty parameter, so the broken formula has to be really broken.
        let e = from_display("=SUM(B2))").unwrap_err();
        assert_eq!(
            &"=SUM(B2))"[e.at..],
            ")",
            "the caret lands on the trailing `)`"
        );
        // The offset is a *byte* offset into the display text, past a multi-byte name.
        let text = "=SUMÅÅ(1))";
        let e = from_display(text).unwrap_err();
        assert!(
            text.is_char_boundary(e.at),
            "a byte offset lands on a char boundary"
        );
        assert_eq!(&text[e.at..], ")");
    }

    #[test]
    fn spans_are_byte_ranges_the_editor_can_colour() {
        let text = "=SUM(B2:B4;Data.A1)";
        let found = spans(text);
        let kinds: Vec<_> = found
            .iter()
            .map(|s| (&text[s.range.clone()], s.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                ("SUM", TokenKind::Func),
                ("B2:B4", TokenKind::Ref),
                ("Data.A1", TokenKind::Ref),
            ]
        );
    }

    #[test]
    fn a_half_typed_formula_scans_without_complaint() {
        // The editor calls this on every keystroke, including `=SUM(B2:`.
        for text in ["=", "=SUM(", "=SUM(B2:", "=SUM(B2:B", "=A", "='"] {
            let _ = spans(text);
        }
        assert_eq!(
            spans("=SUM(B2:").iter().map(|s| s.kind).collect::<Vec<_>>(),
            [TokenKind::Func, TokenKind::Ref]
        );
    }
}
