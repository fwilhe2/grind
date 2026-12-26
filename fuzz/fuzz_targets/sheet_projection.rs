// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

#![no_main]

#[path = "../../sheet/tests/fuzz/mod.rs"]
#[expect(dead_code, reason = "each target holds one of the properties")]
mod property;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        property::projection(text);
    }
});
