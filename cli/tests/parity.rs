// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The parity ratchet: doc/plan.md's phase 6 exit criterion, which asks for "a test that
//! walks the public API and fails on anything unexposed" — now **once per application**
//! (doc/suite.md's R9).
//!
//! Rust cannot reflect over its own API, so this reads the source instead and checks it
//! against a parity document — the same mechanism `funcs::implemented()` is held to by
//! `doc/small-group.md`. Adding a method to an `App` without saying how a user reaches it
//! fails the build; so does leaving a row behind for a method that no longer exists.
//!
//! **The registry is the point of the suite version.** One `APPS` array names every
//! (application, core source, parity document) triple, so a second document type is three
//! lines here rather than a copy of this file. A copy is how two ratchets end up with one of
//! them quietly turned off.

/// Every application, its core's crate root, and the document that has to account for it.
///
/// Read at *compile* time, so this cannot pass by looking in the wrong place at runtime.
const APPS: [App; 3] = [
    App {
        name: "sheet",
        ty: "App",
        core: &[
            ("sheet/src/lib.rs", include_str!("../../sheet/src/lib.rs")),
            (
                "sheet/src/app/charts.rs",
                include_str!("../../sheet/src/app/charts.rs"),
            ),
            (
                "sheet/src/app/fill.rs",
                include_str!("../../sheet/src/app/fill.rs"),
            ),
            (
                "sheet/src/app/paste.rs",
                include_str!("../../sheet/src/app/paste.rs"),
            ),
            (
                "sheet/src/app/rows.rs",
                include_str!("../../sheet/src/app/rows.rs"),
            ),
            (
                "sheet/src/app/shown.rs",
                include_str!("../../sheet/src/app/shown.rs"),
            ),
            (
                "sheet/src/app/sort.rs",
                include_str!("../../sheet/src/app/sort.rs"),
            ),
            (
                "sheet/src/app/formatting.rs",
                include_str!("../../sheet/src/app/formatting.rs"),
            ),
            (
                "sheet/src/app/names.rs",
                include_str!("../../sheet/src/app/names.rs"),
            ),
            (
                "sheet/src/app/spelling.rs",
                include_str!("../../sheet/src/app/spelling.rs"),
            ),
            (
                "sheet/src/app/structure.rs",
                include_str!("../../sheet/src/app/structure.rs"),
            ),
            (
                "sheet/src/app/turns.rs",
                include_str!("../../sheet/src/app/turns.rs"),
            ),
        ],
        parity: include_str!("../../doc/cli-parity-sheet.md"),
        parity_path: "doc/cli-parity-sheet.md",
        least: 12,
    },
    App {
        name: "text",
        ty: "App",
        core: &[
            ("text/src/lib.rs", include_str!("../../text/src/lib.rs")),
            (
                "text/src/app/contents.rs",
                include_str!("../../text/src/app/contents.rs"),
            ),
            (
                "text/src/app/formatting.rs",
                include_str!("../../text/src/app/formatting.rs"),
            ),
            (
                "text/src/app/grammar.rs",
                include_str!("../../text/src/app/grammar.rs"),
            ),
            (
                "text/src/app/layout.rs",
                include_str!("../../text/src/app/layout.rs"),
            ),
            (
                "text/src/app/notes.rs",
                include_str!("../../text/src/app/notes.rs"),
            ),
            (
                "text/src/app/spelling.rs",
                include_str!("../../text/src/app/spelling.rs"),
            ),
            (
                "text/src/app/structure.rs",
                include_str!("../../text/src/app/structure.rs"),
            ),
            (
                "text/src/app/styles.rs",
                include_str!("../../text/src/app/styles.rs"),
            ),
            (
                "text/src/app/table_lines.rs",
                include_str!("../../text/src/app/table_lines.rs"),
            ),
        ],
        parity: include_str!("../../doc/cli-parity-text.md"),
        parity_path: "doc/cli-parity-text.md",
        least: 12,
    },
    App {
        name: "calc",
        ty: "Tape",
        core: &[("sheet/src/calc.rs", include_str!("../../sheet/src/calc.rs"))],
        parity: include_str!("../../doc/cli-parity-calc.md"),
        parity_path: "doc/cli-parity-calc.md",
        least: 8,
    },
];

struct App {
    name: &'static str,
    /// The type whose methods are the application's API: `App`, or the tape's `Tape`.
    ty: &'static str,
    /// Every file holding an `impl` block of `ty`, by path.
    core: &'static [(&'static str, &'static str)],
    parity: &'static str,
    parity_path: &'static str,
    /// The smallest API that is plausibly complete. A scanner that matched nothing would pass
    /// vacuously and quietly retire the ratchet, which is the failure mode actually worth
    /// guarding against.
    least: usize,
}

/// Every `pub fn` in every `impl` block of the application's type, in its files.
fn public_methods(app: &App) -> Vec<&'static str> {
    let mut methods = Vec::new();
    for (path, source) in app.core {
        let mut rest = *source;
        let mut blocks = 0;
        let header = format!("impl {} {{", app.ty);
        while let Some((_, after)) = rest.split_once(header.as_str()) {
            // rustfmt puts the closing brace of a top-level impl in column 0, and nothing
            // inside the block is indented that far.
            let (body, tail) = after
                .split_once("\n}")
                .unwrap_or_else(|| panic!("{path}'s impl block ends"));
            methods.extend(
                body.lines()
                    .map(str::trim)
                    .filter_map(|line| {
                        line.strip_prefix("pub fn ")
                            .or_else(|| line.strip_prefix("pub async fn "))
                    })
                    .filter_map(|rest| rest.split(['(', '<']).next()),
            );
            rest = tail;
            blocks += 1;
        }
        assert!(blocks > 0, "{path} still defines `impl {}`", app.ty);
    }
    methods
}

/// Every method named in a parity document, with the text explaining how it is reached.
fn documented(app: &App) -> Vec<(&'static str, &'static str)> {
    app.parity
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- `"))
        .filter_map(|rest| rest.split_once('`'))
        .map(|(name, how)| (name, how.trim_start_matches([' ', '—']).trim()))
        .collect()
}

#[test]
fn every_core_capability_is_reachable_from_the_cli() {
    for app in &APPS {
        let methods = public_methods(app);
        assert!(
            methods.len() >= app.least,
            "only found {} methods on {}'s App — the scan is broken, not the API",
            methods.len(),
            app.name
        );

        let documented = documented(app);
        for method in &methods {
            let row = documented.iter().find(|(name, _)| name == method);
            let (_, how) = row.unwrap_or_else(|| {
                panic!(
                    "App::{method} is not in {} — expose it from `grind {}`, or say there why \
                     it is not reachable",
                    app.parity_path, app.name
                )
            });
            assert!(
                !how.is_empty(),
                "App::{method} has no explanation in {}",
                app.parity_path
            );
            if let Some(reason) = how.strip_prefix("not exposed:") {
                assert!(
                    reason.trim().len() > 20,
                    "App::{method} is exempted without a real reason: {how:?}"
                );
            }
        }

        eprintln!(
            "cli parity: grind {} — {} public App methods, all accounted for",
            app.name,
            methods.len()
        );
    }
}

#[test]
fn the_parity_document_names_no_method_that_is_gone() {
    for app in &APPS {
        let methods = public_methods(app);
        // Only the rows in the sections about `App`; the last section lists free functions on
        // purpose and says so.
        let (app_rows, _) = app
            .parity
            .split_once("## Beyond `App`")
            .unwrap_or_else(|| panic!("{} still has its trailing section", app.parity_path));

        for line in app_rows.lines() {
            let Some((name, _)) = line
                .trim()
                .strip_prefix("- `")
                .and_then(|rest| rest.split_once('`'))
            else {
                continue;
            };
            assert!(
                methods.contains(&name),
                "{} lists App::{name}, which no longer exists — delete the row",
                app.parity_path
            );
        }
    }
}

/// The vacuity guard for [`App::core`]: a file of `App` methods added under `src/app/` and not to
/// the list above would leave its methods unchecked, which is how `grammar.rs` once passed.
#[test]
fn every_file_of_app_methods_is_read() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    // The tape is one file, already listed.
    for app in APPS.iter().filter(|app| app.ty == "App") {
        let dir = root.join(app.name).join("src/app");
        for entry in std::fs::read_dir(&dir).expect("the app directory") {
            let name = entry.expect("an entry").file_name();
            let name = name.to_string_lossy();
            if name == "mod.rs" || !name.ends_with(".rs") {
                continue;
            }
            let path = format!("{}/src/app/{name}", app.name);
            assert!(
                app.core.iter().any(|(listed, _)| *listed == path),
                "{path} holds App methods and is not in APPS — add it so its methods are checked"
            );
        }
    }
}

#[test]
fn every_app_has_its_own_parity_document() {
    // R9 is per-app, so two applications sharing one document would satisfy every test above
    // while checking half as much. Cheap to assert, and the assertion is the requirement.
    for (i, app) in APPS.iter().enumerate() {
        assert!(
            app.parity_path.contains(app.name),
            "grind {}'s parity document is {} — name it after the app it accounts for",
            app.name,
            app.parity_path
        );
        for other in &APPS[i + 1..] {
            assert_ne!(
                app.parity_path, other.parity_path,
                "grind {} and grind {} share a parity document",
                app.name, other.name
            );
        }
    }
}
