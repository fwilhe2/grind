// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What reads every document of a library. The files are read one after another and nothing is
//! kept, so a request costs what the library weighs and no other waits for it.

use grind_core::DocumentKind;
use grind_core::lint::{Diagnostic, Options, Report};
use serde::Serialize;

use crate::store::Document;

/// `grind lint` over every document.
#[derive(Serialize)]
pub struct Checked {
    /// How many documents were read.
    checked: usize,
    /// The documents something was found in, and the ones that do not read.
    docs: Vec<Findings>,
}

#[derive(Serialize)]
struct Findings {
    id: String,
    name: String,
    diagnostics: Vec<Diagnostic>,
    /// Whether looking stopped at `grind_core::lint::MAX_DIAGNOSTICS`.
    truncated: bool,
    /// Why the document does not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

pub fn lint(documents: Vec<Document>) -> Checked {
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
