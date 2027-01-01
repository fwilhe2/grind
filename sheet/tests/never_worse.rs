// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! **Saving never makes an existing file worse**, held to every spreadsheet vendored here that
//! somebody else's program wrote — R7's documents and the samples — under ten ordinary edits.
//!
//! Each save has two allowed outcomes: it writes, and the file reads back with the edit in it and
//! every byte outside `office:body` the original's; or it is **refused** with `Error::WouldLose`,
//! naming what it would have dropped, and nothing is written. Anything else fails.
//!
//! The refusals are listed, so the list is a ratchet: the day one can be carried, the save goes
//! through, this fails, and the row is deleted.

#[path = "../../core/tests/respell/mod.rs"]
mod respell;

use std::path::PathBuf;

use respell::respelled;

use grind_sheet::model::Pos;
use grind_sheet::{App, Form};

/// Saves refused today, by document and edit — each for a reason the message names.
const REFUSED: &[(&str, &str)] = &[];

type Edit = (&'static str, fn(&App));

const EDITS: &[Edit] = &[
    ("value", |a| {
        a.set_cell(0, Pos::new(0, 0), 7.0).unwrap();
    }),
    ("bold", |a| {
        let bold = grind_sheet::style::CellStyle {
            font_weight: Some("bold".into()),
            ..Default::default()
        };
        a.set_style(0, Pos::new(1, 1), Pos::new(1, 1), Some(bold))
            .unwrap();
    }),
    ("far", |a| {
        a.set_cell(0, Pos::new(300, 2), 5.0).unwrap();
    }),
    ("width", |a| {
        a.set_col_width(0, 0..1, Some("4cm".into())).unwrap();
    }),
    ("height", |a| {
        a.set_row_height(0, 0..1, Some("1cm".into())).unwrap();
    }),
    ("hide", |a| {
        a.set_row_hidden(0, 1..2, true).unwrap();
    }),
    ("rename", |a| {
        a.rename_sheet(0, "Renamed").unwrap();
    }),
    ("add", |a| {
        a.add_sheet("Extra").unwrap();
    }),
    // The last sheet, unless it is the only one shown: a document keeps a sheet to show.
    ("remove", |a| {
        let shown = (0..a.sheet_count())
            .filter(|&i| !a.sheet_hidden(i).unwrap())
            .count();
        let removable = (0..a.sheet_count())
            .rev()
            .find(|&i| shown > 1 || a.sheet_hidden(i).unwrap());
        if let (true, Some(sheet)) = (a.sheet_count() > 1, removable) {
            a.remove_sheet(sheet).unwrap();
        }
    }),
    // The last sheet to the front: every table in the file changes place.
    ("move-sheet", |a| {
        let last = a.sheet_count() - 1;
        a.move_sheet(last, 0).unwrap();
    }),
    ("hide-sheet", |a| {
        if a.sheet_count() > 1 {
            let shown = (0..a.sheet_count()).find(|&i| !a.sheet_hidden(i).unwrap());
            let other = (0..a.sheet_count())
                .filter(|&i| !a.sheet_hidden(i).unwrap())
                .nth(1);
            if let (Some(sheet), Some(_)) = (shown, other) {
                a.set_sheet_hidden(sheet, true).unwrap();
            }
        }
    }),
    ("freeze", |a| {
        a.set_frozen(0, 1, 1).unwrap();
    }),
    ("name", |a| {
        a.set_name("zz_new", "[.$A$1]").unwrap();
    }),
    // A sheet whose contents rows cannot move yet is refused before anything changes, which
    // leaves nothing to save differently.
    ("insert rows", |a| {
        let _ = a.insert_rows(0, 1, 2);
    }),
    ("delete rows", |a| {
        let _ = a.delete_rows(0, 1, 1);
    }),
    ("insert columns", |a| {
        let _ = a.insert_cols(0, 1, 2);
    }),
    ("delete columns", |a| {
        let _ = a.delete_cols(0, 1, 1);
    }),
    // Refused only for a merge or a checkbox in the range, again before anything changes.
    ("sort", |a| {
        let order = grind_sheet::SortOrder {
            keys: vec![grind_sheet::SortKey {
                col: 0,
                descending: true,
                list: None,
            }],
            header: None,
            case_sensitive: false,
        };
        let _ = a.sort(0, Pos::new(0, 0), Pos::new(20, 3), &order);
    }),
];

fn documents() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = ["kb", "samples", "functions"]
        .iter()
        .flat_map(|dir| {
            std::fs::read_dir(
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/data")
                    .join(dir),
            )
            .expect("a fixture directory")
        })
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "fods" || e == "ods"))
        .collect();
    files.sort();
    files
}

/// Everything before `office:body` and after it, which no edit to a cell may touch.
fn outside_body(xml: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let text = String::from_utf8_lossy(xml);
    let start = text.find("<office:body").expect("a body");
    let end = text.rfind("</office:body>").expect("a body");
    (
        text[..start].as_bytes().to_vec(),
        text[end..].as_bytes().to_vec(),
    )
}

/// `text` with every ` xmlns:prefix="…"` taken out.
fn without_declarations(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(" xmlns:") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after
            .find('"')
            .and_then(|open| {
                after[open + 1..]
                    .find('"')
                    .map(|close| open + 1 + close + 1)
            })
            .unwrap_or(after.len());
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// `text` without its `office:settings` element.
fn without_settings(text: &str) -> String {
    match (
        text.find("<office:settings"),
        text.find("</office:settings>"),
    ) {
        (Some(from), Some(to)) => {
            format!(
                "{}{}",
                &text[..from],
                &text[to + "</office:settings>".len()..]
            )
        }
        _ => text.to_owned(),
    }
}

#[test]
fn every_edit_to_somebody_elses_spreadsheet_saves_or_is_refused() {
    let mut refused = Vec::new();
    for path in documents() {
        let bytes = std::fs::read(&path).expect("reads");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let form = if bytes.starts_with(b"PK") {
            Form::Package
        } else {
            Form::Flat
        };
        for (label, edit) in EDITS {
            let app = App::new();
            app.open_bytes(&name, &bytes).expect("opens");
            edit(&app);
            match app.save_bytes(form) {
                Ok(out) => {
                    App::new().open_bytes(&name, &out).unwrap_or_else(|e| {
                        panic!("{name}, {label}: saved a file that does not open: {e}")
                    });
                    if form == Form::Flat {
                        let (before, after) = (outside_body(&bytes), outside_body(&out));
                        // A new automatic style for what the edit wrote is the one thing allowed
                        // to appear outside the body, and only by being added — with the
                        // namespace declarations it needs on the root.
                        // A freeze is LibreOffice's view settings, which the edit itself rewrites.
                        let settings = |text: String| match *label {
                            "freeze" => without_settings(&text),
                            _ => text,
                        };
                        let added = |old: &[u8], new: &[u8]| {
                            let old = settings(without_declarations(&String::from_utf8_lossy(old)));
                            let new = settings(without_declarations(&String::from_utf8_lossy(new)));
                            old.lines().all(|line| new.contains(line))
                        };
                        assert!(
                            added(&before.0, &after.0),
                            "{name}, {label}: the head changed"
                        );
                        assert_eq!(before.1, after.1, "{name}, {label}: the tail changed");
                    }
                }
                Err(grind_sheet::Error::Odf(grind_core::Error::WouldLose(what))) => {
                    assert!(
                        !what.is_empty(),
                        "{name}, {label}: refused without saying why"
                    );
                    refused.push((name.clone(), label.to_string()));
                }
                Err(other) => panic!("{name}, {label}: neither saved nor refused: {other}"),
            }
        }
    }
    let expected: Vec<(String, String)> = REFUSED
        .iter()
        .map(|(n, l)| (n.to_string(), l.to_string()))
        .collect();
    assert_eq!(refused, expected, "the refusals moved — update REFUSED");
}

/// Spaces and line breaks round an attribute's `=` are XML nobody here writes and everybody may:
/// every edit is taken as it is of the usual spelling, and changes the same things.
#[test]
fn a_document_with_its_attributes_spelled_apart_takes_every_edit() {
    for path in documents() {
        let bytes = std::fs::read(&path).expect("reads");
        if bytes.starts_with(b"PK") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let apart = respelled(&String::from_utf8_lossy(&bytes), "\n = ");
        for (label, edit) in EDITS {
            let saved = |bytes: &[u8]| {
                let app = App::new();
                app.open_bytes(&name, bytes).expect("opens");
                edit(&app);
                match app.save_bytes(Form::Flat) {
                    Ok(out) => respelled(&String::from_utf8_lossy(&out), "="),
                    Err(why) => why.to_string(),
                }
            };
            let (usual, found) = (saved(&bytes), saved(apart.as_bytes()));
            if usual != found {
                let differs = usual.lines().zip(found.lines()).find(|(a, b)| a != b);
                panic!("{name}, {label}: {differs:#?}");
            }
        }
    }
}

/// Every element and attribute outside `office:body`, counted — the page layout, the named
/// styles, the fonts, the metadata, the settings.
fn envelope_vocabulary(flat: &[u8]) -> std::collections::BTreeMap<String, usize> {
    use grind_core::odf::envelope;
    let mut whole = envelope::document_vocabulary(flat).expect("reads");
    for (key, count) in envelope::body_vocabulary(flat).expect("reads") {
        if let Some(total) = whole.get_mut(&key) {
            *total = total.saturating_sub(count);
        }
    }
    whole.retain(|_, count| *count > 0);
    whole
}

/// **Saving into the other form is not a way round any of this.** Untouched, a `.ods` saved as a
/// `.fods` (or the reverse) is every element and attribute of the original, counted the same;
/// after an edit nothing outside the body has gone, and an edit a same-form save refuses is
/// refused here too.
#[test]
fn saving_into_the_other_form_carries_everything() {
    use grind_core::odf::{envelope, forms};
    let flat = |bytes: &[u8]| forms::convert(bytes, Form::Flat).expect("converts to flat");
    for path in documents() {
        let bytes = std::fs::read(&path).expect("reads");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let other = match Form::from_path(&path, Form::Flat) {
            Form::Package => Form::Flat,
            _ => Form::Package,
        };
        let original = flat(&bytes);

        let app = App::new();
        app.open_bytes(&name, &bytes).expect("opens");
        let out = app
            .save_bytes(other)
            .unwrap_or_else(|e| panic!("{name}: an untouched save into the other form: {e}"));
        assert_eq!(
            envelope::document_vocabulary(&flat(&out)),
            envelope::document_vocabulary(&original),
            "{name}: not the same document in the other form"
        );

        let before = envelope_vocabulary(&original);
        for (label, edit) in EDITS {
            let app = App::new();
            app.open_bytes(&name, &bytes).expect("opens");
            edit(&app);
            match app.save_bytes(other) {
                Ok(out) => {
                    let after = envelope_vocabulary(&flat(&out));
                    for (key, count) in &before {
                        let left = after.get(key).copied().unwrap_or(0);
                        assert!(
                            left >= *count,
                            "{name}, {label}: {key} went from {count} to {left} in the other form"
                        );
                    }
                }
                Err(grind_sheet::Error::Odf(grind_core::Error::WouldLose(_))) => assert!(
                    REFUSED.iter().any(|(n, l)| *n == name && *l == *label),
                    "{name}, {label}: refused in the other form only"
                ),
                Err(other) => panic!("{name}, {label}: neither saved nor refused: {other}"),
            }
        }
    }
}

/// A cell style with what the model reads (a colour) and what it does not: a rotation, cell
/// protection, shrink-to-fit, a parent style and a conditional `style:map` — the shape
/// LibreOffice writes. B1 names a common style directly.
const STYLED: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:styles>
  <style:style style:name="Accent" style:family="table-cell"><style:text-properties fo:font-style="italic"/></style:style>
 </office:styles>
 <office:automatic-styles>
  <style:style style:name="ce1" style:family="table-cell" style:parent-style-name="Accent">
   <style:table-cell-properties style:rotation-angle="45" style:cell-protect="none" style:shrink-to-fit="true"/>
   <style:text-properties fo:color="#ff0000" fo:font-weight="bold"/>
   <style:map style:condition="cell-content()&gt;3" style:apply-style-name="Accent" style:base-cell-address="Sheet1.A1"/>
  </style:style>
 </office:automatic-styles>
 <office:body>
  <office:spreadsheet>
   <table:table table:name="Sheet1">
    <table:table-row>
     <table:table-cell table:style-name="ce1" office:value-type="float" office:value="1"><text:p>1</text:p></table:table-cell>
     <table:table-cell table:style-name="Accent" office:value-type="float" office:value="2"><text:p>2</text:p></table:table-cell>
    </table:table-row>
   </table:table>
  </office:spreadsheet>
 </office:body>
</office:document>
"##;

/// The element of the automatic style a cell names, out of a flat document.
fn style_of(xml: &str, cell: usize) -> String {
    let tags: Vec<&str> = xml
        .match_indices("<table:table-cell ")
        .map(|(i, _)| &xml[i..])
        .collect();
    let tag = &tags[cell][..tags[cell].find('>').unwrap()];
    let name = tag
        .split("table:style-name=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let start = xml
        .find(&format!("<style:style style:name=\"{name}\""))
        .unwrap();
    let end = start + xml[start..].find("</style:style>").unwrap();
    xml[start..end].to_owned()
}

/// **Restyling a cell keeps everything about its style the model does not read**: a rotation, a
/// protection flag, a parent style or a conditional format survives the first click on Bold, since
/// the new style is the old one's element, renamed, with only what the model owns rewritten.
#[test]
fn restyling_a_cell_keeps_what_the_model_does_not_read() {
    let restyle = |change: fn(&mut grind_sheet::style::CellStyle), col: u32| {
        let app = App::new();
        app.open_bytes("styled.fods", STYLED.as_bytes()).unwrap();
        let pos = Pos::new(0, col);
        let mut style = app.style_at(0, pos).unwrap().unwrap_or_default();
        change(&mut style);
        app.set_style(0, pos, pos, Some(style)).unwrap();
        String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
    };

    let out = restyle(|s| s.background = Some("#ffff00".into()), 0);
    let style = style_of(&out, 0);
    for kept in [
        "style:parent-style-name=\"Accent\"",
        "style:rotation-angle=\"45\"",
        "style:cell-protect=\"none\"",
        "style:shrink-to-fit=\"true\"",
        "fo:color=\"#ff0000\"",
        "fo:font-weight=\"bold\"",
        "<style:map style:condition=",
        "fo:background-color=\"#ffff00\"",
    ] {
        assert!(style.contains(kept), "{kept} is missing from\n{style}");
    }

    // Clearing what the model owns clears exactly that.
    let out = restyle(|s| s.font_weight = None, 0);
    let style = style_of(&out, 0);
    assert!(!style.contains("font-weight"), "{style}");
    assert!(style.contains("style:rotation-angle=\"45\""), "{style}");

    // A cell naming a common style directly keeps it as its new style's parent.
    let out = restyle(|s| s.font_weight = Some("bold".into()), 1);
    let style = style_of(&out, 1);
    assert!(
        style.contains("style:parent-style-name=\"Accent\""),
        "{style}"
    );
    assert!(style.contains("fo:font-weight=\"bold\""), "{style}");
}

/// **An automatic style is nobody's parent**: ODF allows only a common style there. Whatever the
/// file calls `style:` and `fo:`, or with no `fo:` at all, the new style keeps what the old said.
#[test]
fn a_restyled_cell_never_has_an_automatic_style_as_its_parent() {
    let fo = "xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\"";
    assert!(STYLED.contains(fo));
    let unbound = STYLED
        .replace(fo, "")
        .replace("<style:text-properties fo:font-style=\"italic\"/>", "")
        .replace(
            "<style:text-properties fo:color=\"#ff0000\" fo:font-weight=\"bold\"/>",
            "",
        );
    assert!(!unbound.contains("fo:"), "{unbound}");
    let other = STYLED
        .replace("xmlns:fo=", "xmlns:look=")
        .replace(" fo:", " look:");
    let both = other
        .replace("xmlns:style=", "xmlns:s=")
        .replace(" style:", " s:")
        .replace("<style:", "<s:")
        .replace("</style:", "</s:");
    // `fo` for something else: the new style is one of the writer's own.
    let taken = other.replace("xmlns:look=", "xmlns:fo=\"urn:x\" xmlns:look=");
    for (file, patched) in [
        (&unbound, true),
        (&other, true),
        (&both, true),
        (&taken, false),
    ] {
        let app = App::new();
        app.open_bytes("styled.fods", file.as_bytes()).unwrap();
        let pos = Pos::new(0, 0);
        let mut style = app.style_at(0, pos).unwrap().unwrap_or_default();
        style.background = Some("#ffff00".into());
        app.set_style(0, pos, pos, Some(style)).unwrap();
        let out = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
        let style = style_of(&without_declarations(&out), 0);
        assert!(!style.contains("parent-style-name=\"ce"), "{style}");
        for kept in [
            "style:parent-style-name=\"Accent\"",
            "style:cell-protect=\"none\"",
        ] {
            assert_eq!(style.contains(kept), patched, "{kept} in\n{style}");
        }
        let again = App::new();
        again.open_bytes("again.fods", out.as_bytes()).unwrap();
        let look = again.style_at(0, pos).unwrap().unwrap();
        assert_eq!(look.background.as_deref(), Some("#ffff00"));
    }
}

/// Hiding a sheet gives its table a new style; one from a file with its own prefixes keeps what
/// the old one said, under names a reader can resolve.
#[test]
fn a_hidden_sheet_keeps_its_style_whatever_the_file_calls_the_namespaces() {
    let file = r#"<?xml version="1.0"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:t="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:automatic-styles><s:style s:name="ta1" s:family="table" s:master-page-name="Wide"><s:table-properties t:display="true" s:writing-mode="rl-tb"/></s:style></office:automatic-styles><office:body><office:spreadsheet><t:table t:name="One" t:style-name="ta1"><t:table-row><t:table-cell/></t:table-row></t:table><t:table t:name="Two"><t:table-row><t:table-cell/></t:table-row></t:table></office:spreadsheet></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("own.fods", file.as_bytes()).unwrap();
    app.set_sheet_hidden(0, true).unwrap();
    let out = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let new = out.split("style:style ").nth(1).expect("a new style");
    let new = &new[..new.find("</style:style>").unwrap()];
    for said in [
        "style:master-page-name=\"Wide\"",
        "style:writing-mode=\"rl-tb\"",
        "table:display=\"false\"",
    ] {
        assert!(new.contains(said), "{said} in {new}");
    }
    assert_eq!(new.matches(":display=").count(), 1, "{new}");
    let again = App::new();
    again.open_bytes("again.fods", out.as_bytes()).unwrap();
    assert!(again.sheet_hidden(0).unwrap());
}

/// **A byte-order mark does not shift the file under a save.** `quick-xml` measures positions
/// after one, so a reader's ranges would point three bytes early and the first splice would cut
/// `<office:spreadsheet>` short (`sc/qa`'s `tdf117948_CollapseBeforeShape.ods`). Every vendored
/// document, with one put in front.
#[test]
fn a_byte_order_mark_does_not_shift_a_save() {
    for path in documents()
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "fods"))
    {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = [b"\xEF\xBB\xBF".as_slice(), &std::fs::read(&path).unwrap()].concat();
        let app = App::new();
        app.open_bytes(&name, &bytes).expect("opens");
        app.set_cell(0, Pos::new(0, 0), 7.0).unwrap();
        let out = app
            .save_bytes(Form::Flat)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let back = App::new();
        back.open_bytes(&name, &out).expect("reopens");
        assert_eq!(
            value_at(&back, 0, Pos::new(0, 0)).unwrap(),
            grind_sheet::CellValue::Number(7.0),
            "{name}"
        );
    }
}

/// One cell's value, read as everything outside the core reads cells: a 1×1 viewport.
fn value_at(
    app: &grind_sheet::App,
    sheet: usize,
    pos: grind_sheet::Pos,
) -> grind_sheet::Result<grind_sheet::CellValue> {
    let view = app.get_viewport(sheet, pos.row..pos.row + 1, pos.col..pos.col + 1)?;
    Ok(view.get(pos.row, pos.col).cloned().unwrap_or_default())
}
