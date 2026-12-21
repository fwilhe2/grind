// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every input the fuzzer found (`tests/data/fuzz/<target>/`, minimised), held to its target's
//! property without the fuzzer.

mod fuzz;

use std::path::Path;

fn findings(target: &str) -> Vec<Vec<u8>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/fuzz")
        .join(target);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .map(|entry| std::fs::read(entry.expect("readable").path()).expect("readable"))
        .collect();
    found.sort();
    found
}

#[test]
fn xlsx() {
    for input in findings("xlsx") {
        fuzz::xlsx(&input);
    }
}

#[test]
fn docx() {
    for input in findings("docx") {
        fuzz::docx(&input);
    }
}

#[test]
fn csv() {
    for input in findings("csv") {
        fuzz::csv(&input);
    }
}

#[test]
fn markdown() {
    for input in findings("markdown") {
        fuzz::markdown(&input);
    }
}
