// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Frozen rows and columns: LibreOffice's view settings (`doc/ods-format.md` §3.7), read, written
//! for a document with no file behind it, and left as the file had them otherwise.

use grind_sheet::{Document, Form, Sheet};

/// A flat document whose settings are shaped as LibreOffice saves them: the items this model
/// reads among the ones it does not, and two sheets, one frozen.
const SAVED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:ooo="http://openoffice.org/2004/office" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:settings>
  <config:config-item-set config:name="ooo:view-settings">
   <config:config-item config:name="VisibleAreaTop" config:type="int">0</config:config-item>
   <config:config-item-map-indexed config:name="Views">
    <config:config-item-map-entry>
     <config:config-item config:name="ViewId" config:type="string">view1</config:config-item>
     <config:config-item-map-named config:name="Tables">
      <config:config-item-map-entry config:name="Plain">
       <config:config-item config:name="HorizontalSplitMode" config:type="short">0</config:config-item>
       <config:config-item config:name="VerticalSplitMode" config:type="short">0</config:config-item>
      </config:config-item-map-entry>
      <config:config-item-map-entry config:name="Frozen">
       <config:config-item config:name="CursorPositionX" config:type="int">8</config:config-item>
       <config:config-item config:name="HorizontalSplitMode" config:type="short">2</config:config-item>
       <config:config-item config:name="VerticalSplitMode" config:type="short">2</config:config-item>
       <config:config-item config:name="HorizontalSplitPosition" config:type="int">1</config:config-item>
       <config:config-item config:name="VerticalSplitPosition" config:type="int">3</config:config-item>
       <config:config-item config:name="PositionRight" config:type="int">1</config:config-item>
      </config:config-item-map-entry>
     </config:config-item-map-named>
     <config:config-item config:name="ActiveTable" config:type="string">Frozen</config:config-item>
    </config:config-item-map-entry>
   </config:config-item-map-indexed>
  </config:config-item-set>
 </office:settings>
 <office:body>
  <office:spreadsheet>
   <table:table table:name="Plain"><table:table-row><table:table-cell/></table:table-row></table:table>
   <table:table table:name="Frozen"><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row></table:table>
  </office:spreadsheet>
 </office:body>
</office:document>
"#;

fn frozen(doc: &Document) -> Vec<(u32, u32)> {
    doc.sheets.iter().map(Sheet::frozen).collect()
}

#[test]
fn the_view_settings_say_which_rows_and_columns_are_frozen() {
    let doc = grind_sheet::read_bytes("saved.fods", SAVED.as_bytes()).expect("reads");
    assert_eq!(frozen(&doc), [(0, 0), (3, 1)], "rows, then columns");
}

/// A movable split is measured in pixels, and is no freeze.
#[test]
fn a_split_that_is_not_frozen_freezes_nothing() {
    let split = SAVED.replace(
        r#"config:type="short">2</config:config-item>"#,
        r#"config:type="short">1</config:config-item>"#,
    );
    let doc = grind_sheet::read_bytes("split.fods", split.as_bytes()).expect("reads");
    assert_eq!(frozen(&doc), [(0, 0), (0, 0)]);
}

/// A file's own settings are LibreOffice's, and a save carries them as they are.
#[test]
fn a_files_settings_survive_a_save() {
    let app = grind_sheet::App::new();
    app.open_bytes("saved.fods", SAVED.as_bytes())
        .expect("opens");
    // One edit that splices and one that regenerates the sheet.
    app.enter(
        1,
        grind_sheet::Pos::new(1, 0),
        "2",
        grind_sheet::RecalcMode::Document,
    )
    .expect("enters");
    app.set_col_width(1, 0..1, Some("3cm".to_owned()))
        .expect("widens");
    let text = String::from_utf8(app.save_bytes(Form::Flat).expect("writes")).unwrap();
    let settings = |text: &str| {
        let from = text.find("<office:settings>").expect("settings");
        let to = text.find("</office:settings>").expect("settings end");
        text[from..to].to_owned()
    };
    assert_eq!(settings(&text), settings(SAVED));
}

/// A document with no file behind it — an import, a new one — gets settings of its own, in both
/// forms, and nothing for a sheet with nothing frozen.
#[test]
fn a_new_document_says_what_is_frozen_in_either_form() {
    let mut doc = Document::default();
    doc.sheets[0].set_frozen(1, 0);
    let mut second = Sheet::new("Second");
    second.set_frozen(2, 3);
    doc.sheets.push(second);
    doc.sheets.push(Sheet::new("Third"));
    for form in [Form::Flat, Form::Package] {
        let bytes = grind_sheet::write_bytes(&doc, form).expect("writes");
        let back = grind_sheet::read_bytes("back", &bytes).expect("reads back");
        assert_eq!(frozen(&back), [(1, 0), (2, 3), (0, 0)], "{form:?}");
    }
    let flat = grind_sheet::write_bytes(&doc, Form::Flat).expect("writes");
    let flat = String::from_utf8(flat).unwrap();
    assert!(
        flat.contains("xmlns:ooo="),
        "LibreOffice ignores the settings without it"
    );
    assert!(!flat.contains(r#"config:name="Third""#));

    let nothing = grind_sheet::write_bytes(&Document::default(), Form::Flat).expect("writes");
    assert!(
        !String::from_utf8(nothing)
            .unwrap()
            .contains("office:settings")
    );
}

fn frozen_after(
    bytes: &[u8],
    name: &str,
    edit: impl Fn(&grind_sheet::App),
    form: Form,
) -> Document {
    let app = grind_sheet::App::new();
    app.open_bytes(name, bytes).expect("opens");
    edit(&app);
    let saved = app.save_bytes(form).expect("saves");
    grind_sheet::read_bytes("back", &saved).expect("reads back")
}

/// Freezing, changing and unfreezing through `App`, saved into a file that has view settings:
/// only the entries of the sheets that changed are rewritten.
#[test]
fn a_changed_freeze_is_patched_into_the_files_settings() {
    let back = frozen_after(
        SAVED.as_bytes(),
        "saved.fods",
        |app| {
            app.set_frozen(0, 2, 0).unwrap();
            app.set_frozen(1, 0, 0).unwrap();
        },
        Form::Flat,
    );
    assert_eq!(frozen(&back), [(2, 0), (0, 0)]);

    let app = grind_sheet::App::new();
    app.open_bytes("saved.fods", SAVED.as_bytes()).unwrap();
    app.set_frozen(0, 1, 1).unwrap();
    let text = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        text.contains(r#"<config:config-item config:name="PositionRight" config:type="int">1</config:config-item>"#),
        "the unchanged sheet keeps its own items"
    );
    assert!(text.contains(r#"<config:config-item config:name="CursorPositionX""#));
    assert!(app.undo());
    assert_eq!(app.frozen(0).unwrap(), (0, 0));
}

/// Settings under another prefix than LibreOffice's are found by what they are; a file that means
/// something else by `config` keeps its settings, and the save says why it is refused.
#[test]
fn a_freeze_is_patched_whatever_the_files_prefix_is() {
    let other = SAVED
        .replace("xmlns:config=", "xmlns:c=")
        .replace("<config:", "<c:")
        .replace("</config:", "</c:")
        .replace(" config:", " c:");
    let freeze = |app: &grind_sheet::App| app.set_frozen(0, 2, 0).unwrap();
    let was = frozen_after(SAVED.as_bytes(), "saved.fods", freeze, Form::Flat);
    let back = frozen_after(other.as_bytes(), "other.fods", freeze, Form::Flat);
    assert_eq!(frozen(&back), frozen(&was));

    let taken = other.replacen("xmlns:c=", "xmlns:config=\"urn:other\" xmlns:c=", 1);
    let app = grind_sheet::App::new();
    app.open_bytes("taken.fods", taken.as_bytes()).unwrap();
    freeze(&app);
    let why = app.save_bytes(Form::Flat).unwrap_err().to_string();
    assert!(why.contains("frozen rows and columns"), "{why}");
}

/// A file with no view settings, or none at all, gets them when something is frozen — in either
/// form.
#[test]
fn a_freeze_goes_into_a_file_that_had_no_settings() {
    let plain = grind_sheet::write_bytes(&Document::default(), Form::Flat).unwrap();
    let package = grind_sheet::write_bytes(&Document::default(), Form::Package).unwrap();
    for (bytes, name) in [(plain, "plain.fods"), (package, "plain.ods")] {
        for form in [Form::Flat, Form::Package] {
            let back = frozen_after(&bytes, name, |app| app.set_frozen(0, 1, 2).unwrap(), form);
            assert_eq!(frozen(&back), [(1, 2)], "{name} as {form:?}");
        }
    }
}

/// View settings with no sheets in them — what a headless conversion writes — get a view holding
/// the frozen sheet's entry.
#[test]
fn a_freeze_goes_into_view_settings_that_name_no_sheet() {
    let start = SAVED.find("   <config:config-item-map-indexed").unwrap();
    let end = SAVED.find("  </config:config-item-set>").unwrap();
    let bare = format!("{}{}", &SAVED[..start], &SAVED[end..]);
    let before = grind_sheet::read_bytes("bare.fods", bare.as_bytes()).unwrap();
    assert_eq!(frozen(&before), [(0, 0), (0, 0)]);
    let back = frozen_after(
        bare.as_bytes(),
        "bare.fods",
        |app| app.set_frozen(1, 2, 0).unwrap(),
        Form::Flat,
    );
    assert_eq!(frozen(&back), [(0, 0), (2, 0)]);
}

/// Every shape of settings in `tests/data/frozen/files.txt`, each with the sheets to freeze in
/// its title, and in `files.out` all a save writes ahead of the body. A failing test writes what
/// it is now under `target/`: read it, then copy it over.
#[test]
fn a_freeze_is_written_into_whatever_settings_a_file_has() {
    use std::fmt::Write as _;
    const ROOT: &str = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">"#;
    const BODY: &str = r#" <office:body><office:spreadsheet><table:table table:name="One"/><table:table table:name="Two"/><table:table table:name="A&amp;B"/></office:spreadsheet></office:body>"#;
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/frozen");
    let files = std::fs::read_to_string(data.join("files.txt")).unwrap();
    let mut out = String::new();
    for file in files.split("### ").skip(1) {
        let (title, head) = file.split_once('\n').unwrap();
        let app = grind_sheet::App::new();
        let xml = format!("{ROOT}\n{head}{BODY}\n</office:document>\n");
        app.open_bytes("file.fods", xml.as_bytes()).unwrap();
        let (_, freezes) = title.split_once(": ").unwrap();
        for freeze in freezes.split(", ") {
            let mut words = freeze.split(' ');
            let name = words.next().unwrap();
            let sheet = ["One", "Two", "A&B"].iter().position(|n| *n == name);
            let mut count = || words.next().unwrap().parse().unwrap();
            app.set_frozen(sheet.unwrap(), count(), count()).unwrap();
        }
        let saved = app.save_bytes(Form::Flat).unwrap();
        let asked: Vec<(u32, u32)> = (0..3).map(|sheet| app.frozen(sheet).unwrap()).collect();
        let back = grind_sheet::read_bytes("saved.fods", &saved).unwrap();
        assert_eq!(frozen(&back), asked, "{title}");
        let saved = String::from_utf8(saved).unwrap();
        let head = saved.split(BODY).next().unwrap();
        writeln!(out, "### {title}\n{}", head.trim_end()).unwrap();
    }
    if std::fs::read_to_string(data.join("files.out")).unwrap_or_default() != out {
        let now = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("files.out");
        std::fs::write(&now, out).unwrap();
        panic!("a save writes something else: {}", now.display());
    }
}
