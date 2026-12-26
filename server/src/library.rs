// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What reads every document of a library. The files are read one after another and nothing is
//! kept, so a request costs what the library weighs and no other waits for it.

use std::path::Path;

use grind_core::DocumentKind;
use grind_core::lint::{Diagnostic, Options, Report};
use serde::Serialize;

use crate::store::{Document, below};

/// `grind lint` over every document.
#[derive(Serialize)]
pub(crate) struct Checked {
    /// How many documents were read.
    checked: usize,
    /// The documents something was found in, and the ones that do not read.
    docs: Vec<Findings>,
}

#[derive(Serialize)]
struct Findings {
    id: Option<String>,
    name: String,
    diagnostics: Vec<Diagnostic>,
    /// Whether looking stopped at `grind_core::lint::MAX_DIAGNOSTICS`.
    truncated: bool,
    /// Why the document does not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

pub(crate) fn lint(documents: Vec<Document>) -> Checked {
    let mut checked = 0;
    let mut docs = Vec::new();
    for document in documents {
        let (report, error) = match document.read().and_then(|b| lint_one(&document.name, &b)) {
            Ok(report) => {
                checked += 1;
                (report, None)
            }
            Err(why) => (Report::default(), Some(why)),
        };
        if error.is_some() || !report.is_empty() {
            docs.push(Findings {
                id: document.id,
                name: document.name,
                diagnostics: report.diagnostics,
                truncated: report.truncated,
                error,
            });
        }
    }
    Checked { checked, docs }
}

/// What `grind lint` says about the document, spelling and grammar as the settings of the person
/// running the server have them.
fn lint_one(name: &str, bytes: &[u8]) -> Result<Report, String> {
    let options = Options::default();
    match grind_core::kind(bytes) {
        Some(kind @ DocumentKind::Spreadsheet) => {
            let app = grind_sheet::App::new();
            app.open_bytes(name, bytes).map_err(|e| e.to_string())?;
            let _ = grind_spell::preference::load(kind).apply(&app);
            Ok(app.lint(&options))
        }
        Some(kind @ DocumentKind::Text) => {
            let app = grind_text::App::new();
            app.open_bytes(name, bytes).map_err(|e| e.to_string())?;
            let _ = grind_spell::preference::load(kind).apply(&app);
            app.set_checker(Some(std::sync::Arc::new(grind_grammar::Builtin::default())));
            Ok(app.lint(&options))
        }
        _ => Err("not a spreadsheet or a text document".to_owned()),
    }
}

/// Where a library says something.
#[derive(Debug, Default, Serialize)]
pub struct Found {
    /// By document, in the order of their names, and in reading order within one.
    pub hits: Vec<Hit>,
    /// Whether there were more than were asked for.
    pub truncated: bool,
    /// The documents that do not read, which may say it too.
    pub unread: Vec<Unread>,
}

#[derive(Debug, Serialize)]
pub struct Hit {
    /// The document's id in the store; none for a directory searched without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    pub name: String,
    /// `Sheet1.B7`, `p12+40`.
    pub at: String,
    /// What is there, cut to the part around the hit.
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct Unread {
    pub name: String,
    pub error: String,
}

/// Every place the documents below `dir` say `query`, whatever its case.
///
/// # Errors
/// When `dir` is not a directory that can be read.
pub fn search(dir: &Path, query: &str) -> Result<Found, String> {
    let documents = below(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(find(documents, query, usize::MAX))
}

// ponytail: every document is read and parsed for every search, which is linear in the library.
// An index of cells and blocks, rebuilt on save, is the way up once a library is slow to search.
pub(crate) fn find(documents: Vec<Document>, query: &str, most: usize) -> Found {
    let mut found = Found::default();
    for document in documents {
        let places = document
            .read()
            .and_then(|bytes| places(&document.name, &bytes, query));
        match places {
            Ok(places) => {
                for (at, text) in places {
                    if found.hits.len() == most {
                        found.truncated = true;
                        return found;
                    }
                    found.hits.push(Hit {
                        id: document.id.clone(),
                        name: document.name.clone(),
                        at,
                        text,
                    });
                }
            }
            Err(error) => found.unread.push(Unread {
                name: document.name,
                error,
            }),
        }
    }
    found
}

/// The addresses in one document that say `query`, as its find bar has them, with what is there.
fn places(name: &str, bytes: &[u8], query: &str) -> Result<Vec<(String, String)>, String> {
    match grind_core::kind(bytes) {
        Some(DocumentKind::Spreadsheet) => {
            let app = grind_sheet::App::new();
            app.open_bytes(name, bytes).map_err(|e| e.to_string())?;
            let search = grind_sheet::find::Search::new(query);
            let hits = app.find(&search).map_err(|e| e.to_string())?;
            Ok(hits
                .iter()
                .map(|hit| {
                    let first = search.occurrences(&hit.text).first().map_or(0, |r| r.start);
                    let before = hit.text.get(..first).unwrap_or_default().chars().count();
                    (hit.address(), around(&hit.text, before))
                })
                .collect())
        }
        Some(DocumentKind::Text) => {
            let app = grind_text::App::new();
            app.open_bytes(name, bytes).map_err(|e| e.to_string())?;
            Ok(app
                .find_ignoring_case(query)
                .iter()
                .map(|hit| {
                    let offset = hit.note.map_or(hit.offset, |place| place.offset);
                    (hit.address(), around(&hit.text, offset))
                })
                .collect())
        }
        _ => Err("not a spreadsheet or a text document".to_owned()),
    }
}

/// One line of `text`, from a little before character `at`.
fn around(text: &str, at: usize) -> String {
    const BEFORE: usize = 40;
    const LONGEST: usize = 160;
    let from = at.saturating_sub(BEFORE);
    let mut rest = text.chars().skip(from);
    let mut line = String::from(if from > 0 { "…" } else { "" });
    let part = rest.by_ref().take(LONGEST);
    line.extend(part.map(|c| if c.is_control() { ' ' } else { c }));
    if rest.next().is_some() {
        line.push('…');
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_is_shown_with_what_is_around_it_on_one_line() {
        assert_eq!(around("Rent\tfor\nMay", 5), "Rent for May");
        let long = format!("{}Käse{}", "ä".repeat(100), "ö".repeat(300));
        let shown = around(&long, 100);
        assert!(shown.starts_with("…ä") && shown.ends_with("ö…"), "{shown}");
        assert!(shown.contains("Käse"), "{shown}");
        assert_eq!(shown.chars().count(), 162);
    }
}
