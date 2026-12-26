// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The property the metafile fuzz target holds (`fuzz/`), shared with `fuzz_findings.rs`, which
//! holds it over every input a run has found, on stable.

use grind_print::{Fonts, Options, preview};
use grind_text::{App, Caret};

/// Any bytes as each of the two metafiles, a picture in a document: its page is drawn without a
/// panic, whether or not the picture is.
pub fn metafile(bytes: &[u8]) {
    for mime in ["image/x-wmf", "image/x-emf"] {
        let app = App::new();
        let at = Caret {
            block: 0,
            offset: 0,
        };
        let size = Some("5cm".to_owned());
        app.insert_image(at, mime.to_owned(), bytes.to_vec(), size.clone(), size)
            .expect("a paragraph takes a picture");
        preview(&app, Fonts::bundled(), &Options::default(), 0, 0.5).expect("there is a page");
    }
}
