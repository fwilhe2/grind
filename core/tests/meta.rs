// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Metadata read, set and scrubbed on whole files, flat and package.

use std::io::Cursor;

use grind_core::Moment;
use grind_core::odf::names::{CONFIG, OFFICE};
use grind_core::odf::package;
use grind_core::odf::{Meta, MetaChanges, scrub};

const DC: &str = "http://purl.org/dc/elements/1.1/";
const META: &str = "urn:oasis:names:tc:opendocument:xmlns:meta:1.0";

fn flat(meta: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\"?><office:document xmlns:office=\"{OFFICE}\" xmlns:dc=\"{DC}\" \
         xmlns:meta=\"{META}\" xmlns:config=\"{CONFIG}\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
         office:version=\"1.4\" office:mimetype=\"application/vnd.oasis.opendocument.text\">{meta}\
         <office:body><office:text><text:p>Hello</text:p></office:text></office:body></office:document>"
    )
    .into_bytes()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn metadata_is_read_as_written() {
    let doc = flat(
        "<office:meta><dc:title>Report &amp; notes</dc:title><meta:keyword>a</meta:keyword>\
         <meta:keyword>b</meta:keyword><meta:initial-creator>Jane</meta:initial-creator>\
         <dc:creator>Max</dc:creator><meta:creation-date>2020-01-02T03:04:05</meta:creation-date>\
         </office:meta>",
    );
    let meta = Meta::read(&doc).unwrap();
    assert_eq!(meta.title.as_deref(), Some("Report & notes"));
    assert_eq!(meta.keywords, ["a", "b"]);
    assert_eq!(meta.author(), Some("Jane"));
    assert_eq!(meta.creator.as_deref(), Some("Max"));
    assert_eq!(meta.created.as_deref(), Some("2020-01-02T03:04:05"));
    assert_eq!(Meta::read(&flat("")).unwrap(), Meta::default());
    assert_eq!(
        meta.rows(),
        [
            ("Title", "Report & notes".to_owned()),
            ("Keywords", "a, b".to_owned()),
            ("Author", "Jane".to_owned()),
            ("Saved by", "Max".to_owned()),
            ("Created", "2020-01-02T03:04:05".to_owned()),
        ],
        "only what the document states, labelled"
    );
    assert!(
        meta.text()
            .starts_with("Title: Report & notes\nKeywords: a, b\n")
    );
    assert_eq!(Meta::default().text(), Meta::NONE);
}

#[test]
fn setting_a_field_replaces_only_that_field() {
    let doc = flat(
        "<office:meta><dc:title>Old</dc:title><meta:generator>LO</meta:generator></office:meta>",
    );
    let changes = MetaChanges {
        title: Some("New".into()),
        ..MetaChanges::default()
    };
    let out = text(&changes.apply(&doc).unwrap());
    assert!(
        out.contains(
            "<office:meta><meta:generator>LO</meta:generator><dc:title>New</dc:title></office:meta>"
        ),
        "{out}"
    );
    let removed = MetaChanges {
        title: Some(String::new()),
        ..MetaChanges::default()
    };
    let out = removed.apply(&doc).unwrap();
    assert_eq!(Meta::read(&out).unwrap().title, None);
    assert_eq!(Meta::read(&out).unwrap().generator.as_deref(), Some("LO"));
}

#[test]
fn a_document_without_metadata_gains_it_and_its_namespaces() {
    let doc = format!(
        "<office:document xmlns:office=\"{OFFICE}\" office:version=\"1.4\"><office:body/></office:document>"
    );
    let changes = MetaChanges {
        author: Some("Jane".into()),
        keywords: Some(vec!["x".into()]),
        ..MetaChanges::default()
    };
    let out = changes.apply(doc.as_bytes()).unwrap();
    let meta = Meta::read(&out).unwrap();
    assert_eq!(meta.initial_creator.as_deref(), Some("Jane"));
    assert_eq!(meta.creator.as_deref(), Some("Jane"));
    assert_eq!(meta.keywords, ["x"]);
    let out = text(&out);
    assert!(
        out.contains("xmlns:dc=") && out.contains("xmlns:meta="),
        "{out}"
    );
    assert!(out.find("<office:meta>").unwrap() < out.find("<office:body").unwrap());
    // A self-closed one is opened.
    let doc = flat("<office:meta/>");
    let out = changes.apply(&doc).unwrap();
    assert_eq!(Meta::read(&out).unwrap().author(), Some("Jane"));
}

#[test]
fn a_package_gains_a_meta_part_and_its_manifest_entry() {
    let content = flat("");
    let bytes = package::write_package(
        "application/vnd.oasis.opendocument.text",
        &text(&content),
        None,
        &[],
    )
    .unwrap();
    assert!(package::part(&bytes, "meta.xml").is_none());
    let changes = MetaChanges {
        title: Some("T".into()),
        ..MetaChanges::default()
    };
    let out = changes.apply(&bytes).unwrap();
    assert_eq!(Meta::read(&out).unwrap().title.as_deref(), Some("T"));
    let manifest = text(&package::part(&out, "META-INF/manifest.xml").unwrap());
    assert!(manifest.contains("full-path=\"meta.xml\""), "{manifest}");
    // And again, now that it has one: replaced in place.
    let again = MetaChanges {
        title: Some("U".into()),
        ..MetaChanges::default()
    }
    .apply(&out)
    .unwrap();
    assert_eq!(Meta::read(&again).unwrap().title.as_deref(), Some("U"));
    let manifest = text(&package::part(&again, "META-INF/manifest.xml").unwrap());
    assert_eq!(manifest.matches("meta.xml").count(), 1);
}

#[test]
fn the_scrub_takes_out_names_times_and_the_printer() {
    let doc = flat(
        "<office:meta><dc:title>Kept</dc:title><meta:initial-creator>Jane</meta:initial-creator>\
         <dc:creator>Jane</dc:creator><dc:date>2024-05-06T07:08:09</dc:date>\
         <meta:printed-by>Jane</meta:printed-by><meta:editing-duration>PT1H</meta:editing-duration>\
         <meta:generator>LibreOffice/24.2$Linux_X86_64</meta:generator>\
         <meta:template xlink:href=\"/home/jane/t.ott\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"/>\
         <meta:user-defined meta:name=\"Company\">Acme</meta:user-defined></office:meta>\
         <office:settings><config:config-item-set config:name=\"ooo:configuration-settings\">\
         <config:config-item config:name=\"PrinterName\" config:type=\"string\">the office laser</config:config-item>\
         <config:config-item config:name=\"PrinterSetup\" config:type=\"base64Binary\">AAA=</config:config-item>\
         <config:config-item config:name=\"TabsRelativeToIndent\" config:type=\"boolean\">true</config:config-item>\
         </config:config-item-set></office:settings>",
    )
    .into_iter()
    .collect::<Vec<u8>>();
    let doc = text(&doc).replace(
        "<text:p>Hello</text:p>",
        "<text:p>Hello<office:annotation><dc:creator>Jane</dc:creator><dc:date>2024-01-01T00:00:00</dc:date>\
         <meta:creator-initials>JE</meta:creator-initials><text:p>Note</text:p></office:annotation></text:p>\
         <text:tracked-changes><text:changed-region text:id=\"c1\"><text:insertion><office:change-info>\
         <dc:creator>Jane</dc:creator><dc:date>2024-01-01T00:00:00</dc:date></office:change-info>\
         </text:insertion></text:changed-region></text:tracked-changes>",
    );
    let out = text(&scrub(doc.as_bytes(), &Moment::fixed(|_| None)).unwrap());
    for gone in [
        "Jane",
        "JE",
        "2024",
        "LibreOffice",
        "ada/t.ott",
        "Acme",
        "laser",
        "AAA=",
    ] {
        assert!(!out.contains(gone), "{gone} is still in {out}");
    }
    for kept in [
        "<dc:title>Kept</dc:title>",
        "TabsRelativeToIndent",
        "<text:p>Note</text:p>",
        "Hello",
    ] {
        assert!(out.contains(kept), "{kept} went from {out}");
    }
    assert!(
        out.contains(
            "<office:change-info><dc:creator></dc:creator><dc:date>2026-01-01T00:00:00</dc:date>"
        ),
        "{out}"
    );
}

#[test]
fn a_scrubbed_package_dates_every_entry_alike() {
    let content = flat("<office:meta><dc:creator>Jane</dc:creator></office:meta>");
    let bytes = package::write_package(
        "application/vnd.oasis.opendocument.text",
        &text(&content),
        None,
        &[],
    )
    .unwrap();
    let moment = Moment::from_unix(1_700_000_000);
    let out = scrub(&bytes, &moment).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
    assert_eq!(archive.by_index(0).unwrap().name().unwrap(), "mimetype");
    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i).unwrap();
        let time = entry.last_modified().unwrap();
        assert_eq!(
            (time.year(), time.month(), time.day()),
            (2023, 11, 14),
            "{:?}",
            entry.name()
        );
    }
    assert!(!text(&package::content_xml(&out).unwrap()).contains("Jane"));
}

#[test]
fn a_window_edits_five_fields_and_changes_only_those_it_edited() {
    let meta = Meta {
        title: Some("Budget".into()),
        keywords: vec!["money".into(), "plan".into()],
        initial_creator: Some("Ada".into()),
        creator: Some("Grace".into()),
        ..Meta::default()
    };
    let fields = meta.editable();
    assert_eq!(fields[0], ("Title", "Budget".to_owned()));
    assert_eq!(fields[3], ("Keywords", "money, plan".to_owned()));
    assert_eq!(fields[4], ("Author", "Ada".to_owned()));
    let unedited = MetaChanges::edited(&meta, fields.map(|(_, value)| value));
    assert!(unedited.is_empty(), "{unedited:?}");

    let edited = MetaChanges::edited(
        &meta,
        [
            "Budget 2027".into(),
            String::new(),
            String::new(),
            " money ,  ".into(),
            "Ada".into(),
        ],
    );
    assert_eq!(
        edited,
        MetaChanges {
            title: Some("Budget 2027".into()),
            keywords: Some(vec!["money".into()]),
            ..MetaChanges::default()
        }
    );
    let after = edited.onto(meta.clone());
    assert_eq!(after.title.as_deref(), Some("Budget 2027"));
    assert_eq!(after.keywords, ["money"]);
    assert_eq!(
        after.creator.as_deref(),
        Some("Grace"),
        "the author was not edited"
    );

    let cleared = MetaChanges {
        title: Some(String::new()),
        ..MetaChanges::default()
    };
    assert_eq!(
        edited.then(&cleared).onto(meta).title,
        None,
        "the later one wins"
    );
}

#[test]
fn every_field_is_read_from_its_own_element() {
    let doc = flat(
        "<office:meta><dc:subject>S</dc:subject><dc:description>D</dc:description>\
         <dc:language>de-DE</dc:language><dc:date>2024-05-06T07:08:09</dc:date>\
         <dc:title><![CDATA[a<b]]></dc:title><meta:generator>G</meta:generator></office:meta>",
    );
    let meta = Meta::read(&doc).unwrap();
    assert_eq!(
        meta,
        Meta {
            title: Some("a<b".into()),
            subject: Some("S".into()),
            description: Some("D".into()),
            language: Some("de-DE".into()),
            modified: Some("2024-05-06T07:08:09".into()),
            generator: Some("G".into()),
            ..Meta::default()
        }
    );
    assert_eq!(
        meta.read_only_rows(),
        [
            ("Language", "de-DE".to_owned()),
            ("Modified", "2024-05-06T07:08:09".to_owned()),
            ("Generator", "G".to_owned()),
        ]
    );
}

/// Only `office:meta`'s own children are fields: not an element that is also called `meta`, and
/// not what a field holds inside it.
#[test]
fn fields_are_office_metas_children_only() {
    let doc = flat(
        "<x:meta xmlns:x=\"urn:x\"><dc:title>Wrong</dc:title></x:meta>\
         <office:meta><dc:title>A<x:b xmlns:x=\"urn:x\"/>B</dc:title><dc:subject>S</dc:subject>\
         </office:meta>",
    );
    let meta = Meta::read(&doc).unwrap();
    assert_eq!(meta.title.as_deref(), Some("AB"));
    assert_eq!(meta.subject.as_deref(), Some("S"));
}

#[test]
fn one_field_is_set_by_its_label_in_any_case() {
    let meta = Meta {
        title: Some("Old".into()),
        ..Meta::default()
    };
    let changes = MetaChanges::one(&meta, "SUBJECT", "New").unwrap();
    assert_eq!(
        changes,
        MetaChanges {
            subject: Some("New".into()),
            ..MetaChanges::default()
        }
    );
    assert!(!changes.is_empty());
    assert_eq!(MetaChanges::one(&meta, "Generator", "x"), None);
}

#[test]
fn every_editable_field_replaces_what_was_there() {
    let doc = flat(
        "<office:meta><dc:subject>s</dc:subject><dc:description>d</dc:description>\
         <meta:keyword>k</meta:keyword><meta:initial-creator>a</meta:initial-creator>\
         <dc:creator>a</dc:creator></office:meta>",
    );
    let changes = MetaChanges {
        subject: Some("S".into()),
        description: Some("D".into()),
        keywords: Some(vec!["K".into()]),
        author: Some("A".into()),
        ..MetaChanges::default()
    };
    let out = text(&changes.apply(&doc).unwrap());
    for element in [
        "dc:subject",
        "dc:description",
        "meta:keyword",
        "meta:initial-creator",
        "dc:creator",
    ] {
        assert_eq!(out.matches(&format!("<{element}>")).count(), 1, "{out}");
    }
    assert_eq!(Meta::read(out.as_bytes()).unwrap().keywords, ["K"]);
}

/// A comment's author is not the document's.
#[test]
fn setting_the_author_leaves_a_comments_author_alone() {
    let doc = text(&flat("")).replace(
        "<text:p>Hello</text:p>",
        "<text:p>Hello<office:annotation><dc:creator>Bob</dc:creator><text:p>Note</text:p>\
         </office:annotation></text:p>",
    );
    let changes = MetaChanges {
        author: Some("Jane".into()),
        ..MetaChanges::default()
    };
    let out = text(&changes.apply(doc.as_bytes()).unwrap());
    assert!(out.contains("<dc:creator>Bob</dc:creator>"), "{out}");
}

#[test]
fn a_flat_file_with_a_byte_order_mark_is_set_in_place() {
    let mut doc = b"\xEF\xBB\xBF".to_vec();
    doc.extend(flat("<office:meta><dc:title>Old</dc:title></office:meta>"));
    let changes = MetaChanges {
        title: Some("New".into()),
        ..MetaChanges::default()
    };
    let out = changes.apply(&doc).unwrap();
    let expected = text(&doc).replace(
        "<office:meta><dc:title>Old</dc:title></office:meta>",
        "<office:meta><dc:title>New</dc:title></office:meta>",
    );
    assert_eq!(text(&out), expected);
}

/// A new `meta.xml` takes the version `content.xml` declares, and is declared in the manifest
/// before its end tag; `mimetype` stays first and stored.
#[test]
fn a_new_meta_part_follows_the_content_and_the_manifest() {
    let content = text(&flat("")).replace("office:version=\"1.4\"", "office:version=\"1.3\"");
    let bytes = package::write_package(
        "application/vnd.oasis.opendocument.text",
        &content,
        None,
        &[],
    )
    .unwrap();
    let out = MetaChanges {
        title: Some("T".into()),
        ..MetaChanges::default()
    }
    .apply(&bytes)
    .unwrap();
    let meta = text(&package::part(&out, "meta.xml").unwrap());
    assert!(meta.contains("office:version=\"1.3\""), "{meta}");
    let manifest = text(&package::part(&out, "META-INF/manifest.xml").unwrap());
    assert!(
        manifest.find("full-path=\"meta.xml\"").unwrap()
            < manifest.find("</manifest:manifest>").unwrap(),
        "{manifest}"
    );
    let mut archive = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
    let first = archive.by_index_raw(0).unwrap();
    assert_eq!(first.name().unwrap(), "mimetype");
    assert_eq!(first.compression(), zip::CompressionMethod::Stored);
}

#[test]
fn the_scrub_takes_out_every_printer_and_database_setting_and_nothing_named_alike() {
    let doc = flat(
        "<office:settings><config:config-item-set config:name=\"s\">\
         <config:config-item config:type=\"string\" config:name=\"PrintFaxName\">fax</config:config-item>\
         <config:config-item config:type=\"string\" config:name=\"CurrentDatabaseDataSource\">db</config:config-item>\
         <config:config-item config:type=\"string\" config:name=\"PrintTables\">kept</config:config-item>\
         </config:config-item-set></office:settings>",
    );
    let out = text(&scrub(&doc, &Moment::fixed(|_| None)).unwrap());
    assert!(!out.contains("fax") && !out.contains(">db<"), "{out}");
    assert!(out.contains("kept"), "{out}");
}

/// Signatures go, from the package and its manifest; a picture whose name says so stays.
#[test]
fn the_scrub_drops_signatures_only() {
    use std::io::Write as _;
    let manifest = "<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\">\
        <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/>\
        <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
        <manifest:file-entry manifest:full-path=\"META-INF/documentsignatures.xml\" manifest:media-type=\"\"/>\
        <manifest:file-entry manifest:full-path=\"Pictures/signatures.png\" manifest:media-type=\"image/png\"/>\
        </manifest:manifest>";
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in [
        ("mimetype", &b"application/vnd.oasis.opendocument.text"[..]),
        ("content.xml", &flat("")[..]),
        ("META-INF/manifest.xml", manifest.as_bytes()),
        ("META-INF/documentsignatures.xml", b"<s/>"),
        ("Pictures/signatures.png", b"png"),
    ] {
        w.start_file(name, options).unwrap();
        w.write_all(bytes).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    let out = scrub(&bytes, &Moment::fixed(|_| None)).unwrap();
    assert_eq!(
        package::entry_names(&out),
        [
            "mimetype",
            "content.xml",
            "META-INF/manifest.xml",
            "Pictures/signatures.png"
        ]
    );
    let manifest = text(&package::part(&out, "META-INF/manifest.xml").unwrap());
    assert!(!manifest.contains("documentsignatures"), "{manifest}");
    assert!(manifest.contains("Pictures/signatures.png"), "{manifest}");
    assert!(manifest.contains("full-path=\"content.xml\""), "{manifest}");
}
