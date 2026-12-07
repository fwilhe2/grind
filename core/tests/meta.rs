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
