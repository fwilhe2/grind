// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A `.rhai` script: completion and hover from the host vocabulary, and syntax errors. **Not a
//! Rhai analyser**: it does not know what `s` holds or what the script's own functions return. It
//! knows the vocabulary `grind build` registers — read out of `grind definitions`' text — with
//! each registration's documentation: methods and properties after a `.`, free functions
//! elsewhere, so `s.pu` offers `push` rather than everything starting `pu`.
//!
//! The syntax check is [`crate::Host::check_script`], which compiles and never evaluates.

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionItemLabelDetails, Diagnostic, DiagnosticSeverity,
    Documentation, Hover, HoverContents, InsertTextFormat, MarkupContent, MarkupKind, Position,
    Range,
};

use crate::lines::Lines;

/// One registration, as the definition file spells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Function {
    pub name: String,
    /// Every parameter, the receiver included, as `(name, type)`.
    pub params: Vec<(String, String)>,
    pub returns: Option<String>,
    pub doc: String,
    /// Called as `x.name(…)`: the first parameter is a host type, which Rhai spells with a
    /// capital — `grind_build::snippets`' rule, for the same reason.
    pub method: bool,
    /// Read as `x.name`, with no call.
    pub property: bool,
}

impl Function {
    /// The parameters a caller writes: the receiver dropped for a method.
    fn written(&self) -> &[(String, String)] {
        if self.method {
            &self.params[1..]
        } else {
            &self.params
        }
    }

    fn signature(&self) -> String {
        let params: Vec<String> = self
            .written()
            .iter()
            .map(|(name, ty)| format!("{name}: {ty}"))
            .collect();
        let receiver = if self.method {
            format!("{}.", self.params[0].1)
        } else {
            String::new()
        };
        let returns = self
            .returns
            .as_deref()
            .filter(|r| *r != "()")
            .map_or_default(|r| format!(" -> {r}"));
        if self.property {
            format!("{receiver}{}{returns}", self.name)
        } else {
            format!("{receiver}{}({}){returns}", self.name, params.join(", "))
        }
    }

    fn markdown(&self) -> String {
        format!("```rhai\n{}\n```\n\n{}", self.signature(), self.doc)
    }

    fn completion(&self) -> CompletionItem {
        let insert = if self.property {
            self.name.clone()
        } else {
            let stops: Vec<String> = self
                .written()
                .iter()
                .enumerate()
                .map(|(i, (name, _))| format!("${{{}:{name}}}", i + 1))
                .collect();
            format!("{}({})", self.name, stops.join(", "))
        };
        let params: Vec<&str> = self.written().iter().map(|(n, _)| n.as_str()).collect();
        CompletionItem {
            label: self.name.clone(),
            label_details: Some(CompletionItemLabelDetails {
                detail: (!self.property).then(|| format!("({})", params.join(", "))),
                description: self.returns.clone().filter(|r| r != "()"),
            }),
            kind: Some(match (self.property, self.method) {
                (true, _) => CompletionItemKind::PROPERTY,
                (false, true) => CompletionItemKind::METHOD,
                (false, false) => CompletionItemKind::FUNCTION,
            }),
            detail: Some(self.signature()),
            documentation: Some(Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                value: self.doc.clone(),
            })),
            insert_text: Some(insert),
            insert_text_format: Some(InsertTextFormat::SNIPPET),
            filter_text: Some(self.name.clone()),
            ..CompletionItem::default()
        }
    }
}

/// Every function `grind definitions` printed, in its order.
pub(crate) fn vocabulary(definitions: &str) -> Vec<Function> {
    let mut functions = Vec::new();
    let mut doc: Vec<String> = Vec::new();
    for line in definitions.lines() {
        let line = line.trim();
        if let Some(text) = line.strip_prefix("///") {
            doc.push(text.trim_prefix(' ').to_owned());
            continue;
        }
        let Some(signature) = line.strip_circumfix("fn ", ';') else {
            doc.clear();
            continue;
        };
        if let Some(function) = parse(signature, doc.join("\n")) {
            functions.push(function);
        }
        doc.clear();
    }
    functions
}

/// `push(sheet: Sheet, row: Row) -> int`, or `get rows(sheet: Sheet) -> int`.
fn parse(signature: &str, doc: String) -> Option<Function> {
    let property = signature.starts_with("get ") || signature.starts_with("set ");
    let signature = signature
        .trim_start_matches("get ")
        .trim_start_matches("set ");
    let (name, rest) = signature.split_once('(')?;
    let (params, tail) = rest.split_once(')')?;
    let params: Vec<(String, String)> = params
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once(':') {
            Some((name, ty)) => (name.trim().to_owned(), ty.trim().to_owned()),
            None => (p.to_owned(), "?".to_owned()),
        })
        .collect();
    let method = params
        .first()
        .is_some_and(|(_, ty)| ty.starts_with(|c: char| c.is_ascii_uppercase()));
    let returns = tail.trim().strip_prefix("->").map(|r| r.trim().to_owned());
    Some(Function {
        name: name.trim().to_owned(),
        params,
        returns,
        doc,
        method,
        property: property && method,
    })
}

/// Whether the word at `start` follows a `.` — `s.pu`, or a bare `s.` just typed.
fn after_dot(text: &str, start: usize) -> bool {
    text[..start].ends_with('.')
}

/// Completion at a position: methods after a dot, free functions anywhere else, one item per
/// registration so every overload's parameters are on offer.
pub(crate) fn complete(
    vocabulary: &[Function],
    lines: &Lines,
    at: Position,
) -> Vec<CompletionItem> {
    let offset = lines.offset(at);
    let (word, _) = lines.word_at(offset);
    let dotted = after_dot(lines.text(), word.start);
    vocabulary
        .iter()
        .filter(|f| f.method == dotted)
        .map(Function::completion)
        .collect()
}

/// Hover over a name: every registration of it, with its documentation.
pub(crate) fn hover(vocabulary: &[Function], lines: &Lines, at: Position) -> Option<Hover> {
    let offset = lines.offset(at);
    let (span, word) = lines.word_at(offset);
    if word.is_empty() {
        return None;
    }
    let dotted = after_dot(lines.text(), span.start);
    let mut matching: Vec<&Function> = vocabulary.iter().filter(|f| f.name == word).collect();
    // After a dot it is a method; anywhere else prefer the free function, and fall back to
    // every registration of the name rather than to nothing.
    if matching.iter().any(|f| f.method == dotted) {
        matching.retain(|f| f.method == dotted);
    }
    if matching.is_empty() {
        return None;
    }
    let value = matching
        .iter()
        .map(|f| f.markdown())
        .collect::<Vec<_>>()
        .join("\n\n---\n\n");
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        range: Some(lines.range(span)),
    })
}

/// A syntax error, where the compiler put it.
pub(crate) fn diagnostics(lines: &Lines, error: Option<crate::ScriptError>) -> Vec<Diagnostic> {
    let Some(error) = error else {
        return Vec::new();
    };
    let start = match (error.line, error.column) {
        (Some(line), Some(column)) => lines.at_line_column(line as usize, column as usize),
        (Some(line), None) => lines.at_line_column(line as usize, 1),
        _ => Position::new(0, 0),
    };
    let end = Position::new(start.line, start.character + 1);
    vec![Diagnostic {
        range: Range { start, end },
        severity: Some(DiagnosticSeverity::ERROR),
        source: Some("grind".to_owned()),
        message: error.message,
        ..Diagnostic::default()
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFINITIONS: &str = "module static;

/// A sheet with a name.
fn sheet(name: string) -> Sheet;

/// Append a row.
///
/// Second paragraph.
fn push(sheet: Sheet, row: Row) -> int;

/// How many rows.
fn get rows(sheet: Sheet) -> int;
";

    #[test]
    fn the_definition_file_is_read_as_functions_methods_and_properties() {
        let v = vocabulary(DEFINITIONS);
        assert_eq!(v.len(), 3);
        assert!(!v[0].method && !v[0].property);
        assert!(v[1].method && !v[1].property);
        assert_eq!(v[1].doc, "Append a row.\n\nSecond paragraph.");
        assert_eq!(v[1].signature(), "Sheet.push(row: Row) -> int");
        assert!(v[2].method && v[2].property);
        assert_eq!(v[2].signature(), "Sheet.rows -> int");
    }

    #[test]
    fn after_a_dot_only_methods_are_offered() {
        let v = vocabulary(DEFINITIONS);
        let text = "let s = sheet(\"A\");\ns.\n";
        let lines = Lines::new(text);
        let names = |at| -> Vec<String> {
            complete(&v, &lines, at)
                .into_iter()
                .map(|c| c.label)
                .collect()
        };
        assert_eq!(names(Position::new(1, 2)), ["push", "rows"]);
        assert_eq!(
            names(Position::new(0, 9)),
            ["sheet"],
            "no dot, a free function"
        );
        let push = complete(&v, &lines, Position::new(1, 2)).remove(0);
        assert_eq!(push.insert_text.as_deref(), Some("push(${1:row})"));
    }

    #[test]
    fn a_completion_says_what_a_registration_takes_and_gives() {
        let v = vocabulary(DEFINITIONS);
        let items: Vec<CompletionItem> = v.iter().map(Function::completion).collect();
        let details = |item: &CompletionItem| {
            let details = item.label_details.clone().expect("label details");
            (details.detail, details.description)
        };
        assert_eq!(
            details(&items[0]),
            (Some("(name)".to_owned()), Some("Sheet".to_owned()))
        );
        assert_eq!(details(&items[2]), (None, Some("int".to_owned())));
        let kinds: Vec<_> = items.iter().map(|i| i.kind).collect();
        assert_eq!(
            kinds,
            [
                Some(CompletionItemKind::FUNCTION),
                Some(CompletionItemKind::METHOD),
                Some(CompletionItemKind::PROPERTY)
            ]
        );
        assert_eq!(
            items[1].detail.as_deref(),
            Some("Sheet.push(row: Row) -> int")
        );
        assert_eq!(items[1].filter_text.as_deref(), Some("push"));
        assert_eq!(items[1].insert_text_format, Some(InsertTextFormat::SNIPPET));
        assert_eq!(items[2].insert_text.as_deref(), Some("rows"));

        let nothing = vocabulary("fn clear(sheet: Sheet) -> ();");
        assert_eq!(
            details(&nothing[0].completion()),
            (Some("()".to_owned()), None)
        );
    }

    #[test]
    fn documentation_belongs_to_the_function_right_under_it() {
        let v = vocabulary("/// Lost.\nmodule static;\nfn text() -> Text;");
        assert_eq!(v[0].doc, "");
    }

    #[test]
    fn a_syntax_error_is_one_character_where_the_compiler_put_it() {
        let lines = Lines::new("let a = 1;\nlet = 2;\n");
        let error = |line, column| crate::ScriptError {
            line,
            column,
            message: "expected a name".to_owned(),
        };
        let range = |found: Vec<Diagnostic>| {
            let d = &found[0];
            assert_eq!(d.severity, Some(DiagnosticSeverity::ERROR));
            assert_eq!(d.message, "expected a name");
            d.range
        };
        let at = |line, character| Position::new(line, character);
        assert_eq!(
            range(diagnostics(&lines, Some(error(Some(2), Some(5))))),
            Range {
                start: at(1, 4),
                end: at(1, 5)
            }
        );
        assert_eq!(
            range(diagnostics(&lines, Some(error(Some(2), None)))),
            Range {
                start: at(1, 0),
                end: at(1, 1)
            }
        );
        assert_eq!(
            range(diagnostics(&lines, Some(error(None, None)))),
            Range {
                start: at(0, 0),
                end: at(0, 1)
            }
        );
        assert_eq!(diagnostics(&lines, None), []);
    }

    #[test]
    fn hover_names_the_method_after_a_dot() {
        let v = vocabulary(DEFINITIONS);
        let lines = Lines::new("s.push(r);");
        let hover = hover(&v, &lines, Position::new(0, 3)).expect("a method");
        let HoverContents::Markup(text) = hover.contents else {
            panic!("markdown")
        };
        assert!(
            text.value.contains("Sheet.push(row: Row) -> int"),
            "{}",
            text.value
        );
        assert!(text.value.contains("Append a row."));
        assert!(
            super::hover(&v, &lines, Position::new(0, 8)).is_none(),
            "`r` is the script's own"
        );
        // A free function after a dot is still described, rather than nothing.
        let lines = Lines::new("s.sheet");
        let hover = super::hover(&v, &lines, Position::new(0, 3)).expect("the function");
        let HoverContents::Markup(text) = hover.contents else {
            panic!("markdown")
        };
        assert!(
            text.value.contains("sheet(name: string) -> Sheet"),
            "{}",
            text.value
        );
        assert!(!text.value.contains("push"), "{}", text.value);
    }
}
