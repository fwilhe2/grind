// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every input the fuzzer found (`tests/data/fuzz/<target>/`, minimised), held to its target's
//! property without the fuzzer.

mod fuzz;

use std::path::Path;

fn findings(target: &str) -> Vec<(String, Vec<u8>)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/fuzz")
        .join(target);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .map(|entry| {
            let path = entry.expect("readable").path();
            let name = path
                .file_name()
                .expect("a file")
                .to_string_lossy()
                .into_owned();
            (name, std::fs::read(&path).expect("readable"))
        })
        .collect();
    found.sort();
    found
}

fn text(name: &str, bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|_| panic!("{name}: not UTF-8"))
}

#[test]
fn formula() {
    for (name, bytes) in findings("formula") {
        fuzz::formula(&text(&name, bytes));
    }
}

#[test]
fn document() {
    for (_, bytes) in findings("document") {
        fuzz::document(&bytes);
    }
}

#[test]
fn content() {
    for (name, bytes) in findings("content") {
        fuzz::content(&text(&name, bytes));
    }
}

#[test]
fn projection() {
    for (name, bytes) in findings("projection") {
        fuzz::projection(&text(&name, bytes));
    }
}

#[test]
fn evaluate() {
    for (name, bytes) in findings("evaluate") {
        fuzz::evaluate(&text(&name, bytes));
    }
}

#[test]
fn html() {
    for (name, bytes) in findings("html") {
        fuzz::html(&text(&name, bytes));
    }
}

#[test]
fn tape() {
    for (name, bytes) in findings("tape") {
        fuzz::tape(&text(&name, bytes));
    }
}
