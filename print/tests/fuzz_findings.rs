// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every metafile the fuzzer found (`tests/data/fuzz/metafile/`, minimised), held to its target's
//! property without the fuzzer.

mod fuzz;

#[test]
fn metafile() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/fuzz/metafile");
    for entry in std::fs::read_dir(dir).into_iter().flatten() {
        fuzz::metafile(&std::fs::read(entry.unwrap().path()).unwrap());
    }
}
