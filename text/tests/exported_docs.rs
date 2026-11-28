// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The repository's Markdown documents that are exports of a flat text document: each must be
//! exactly what Export Markdown makes of its `.fodt` today, pictures included. The `.fodt` is the
//! source; a fix made in the `.md` alone is lost at the next export, so it fails here instead.

use std::path::Path;

use grind_text::App;
use grind_text::commonmark::Pictures;

/// Each pair as `(source, export)`, relative to the repository's root.
const EXPORTS: [(&str, &str); 2] = [
    ("README.fodt", "README.md"),
    ("doc/user-guide.fodt", "doc/user-guide.md"),
];

#[test]
fn every_exported_markdown_matches_its_source() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for (source, export) in EXPORTS {
        let app = App::new();
        app.open_file(&root.join(source)).unwrap();
        let exported = app
            .export_markdown(0..app.block_count(), &Pictures::beside(export))
            .unwrap();
        let written = std::fs::read_to_string(root.join(export)).unwrap();
        assert!(
            exported.markdown == written,
            "{export} is not the export of {source}: edit {source} and export it again \
             (Export Markdown, or `grind text export-md {source} --out {export}`)"
        );
        let base = root.join(export);
        let base = base.parent().unwrap();
        for picture in &exported.pictures {
            let on_disk = std::fs::read(base.join(&picture.path)).unwrap_or_default();
            assert!(
                on_disk == picture.data,
                "{} beside {export} is not the picture {source} holds",
                picture.path
            );
        }
    }
}
