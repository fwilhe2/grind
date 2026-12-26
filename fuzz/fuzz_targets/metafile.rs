// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

#![no_main]

#[path = "../../print/tests/fuzz/mod.rs"]
mod property;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    property::metafile(data);
});
