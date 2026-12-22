// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind_core::odf::forms` — a document moved between ODF's two forms, held to carrying every
//! element of it and to refusing, by name, what the other form has no place for. Fixtures are
//! written out here rather than vendored so a reviewer can read every part of them.

use std::assert_matches;
use std::io::{Cursor, Write};

use grind_core::Error;
use grind_core::odf::{Form, envelope, forms::convert, package};

const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
    xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
    xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
    xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
    xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
    xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" \
    xmlns:config=\"urn:oasis:names:tc:opendocument:xmlns:config:1.0\" \
    xmlns:xlink=\"http://www.w3.org/1999/xlink\"";

/// A flat text document with every part a flat document has, a footnote the body owns and
/// nothing models, a picture, and a chart embedded inline.
fn flat() -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document {NS} \
         office:version=\"1.4\" office:mimetype=\"application/vnd.oasis.opendocument.text\">\
         <office:meta><meta:generator>hand</meta:generator></office:meta>\
         <office:settings><config:config-item-set config:name=\"view\"/></office:settings>\
         <office:font-face-decls><style:font-face style:name=\"Serif\" \
         svg:font-family=\"Serif\"/></office:font-face-decls>\
         <office:styles><style:style style:name=\"Standard\" style:family=\"paragraph\"/>\
         </office:styles>\
         <office:automatic-styles><style:page-layout style:name=\"pm1\"/>\
         <style:style style:name=\"P1\" style:family=\"paragraph\"/></office:automatic-styles>\
         <office:master-styles><style:master-page style:name=\"Standard\" \
         style:page-layout-name=\"pm1\"/></office:master-styles>\
         <office:body><office:text><text:p text:style-name=\"P1\">Note\
         <text:note text:id=\"n1\"><text:note-citation>1</text:note-citation>\
         <text:note-body><text:p>body</text:p></text:note-body></text:note></text:p>\
         <text:p><draw:frame><draw:image><office:binary-data>iVBORw==</office:binary-data>\
         </draw:image></draw:frame><draw:frame><draw:object>\
         <office:document office:version=\"1.4\" \
         office:mimetype=\"application/vnd.oasis.opendocument.chart\">\
         <office:body><office:chart/></office:body></office:document>\
         </draw:object></draw:frame></text:p>\
         </office:text></office:body></office:document>"
    )
    .into_bytes()
}

fn package(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        w.start_file(*name, options).unwrap();
        w.write_all(bytes).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn content(body: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-content {NS} \
         office:version=\"1.4\"><office:body><office:text>{body}</office:text></office:body>\
         </office:document-content>"
    )
    .into_bytes()
}

const TEXT: &[u8] = b"application/vnd.oasis.opendocument.text";

#[test]
fn a_flat_document_becomes_a_package_and_comes_back_with_every_element() {
    let original = flat();
    let package = convert(&original, Form::Package).expect("converts");
    let names = package::entry_names(&package);
    for name in [
        "mimetype",
        "META-INF/manifest.xml",
        "content.xml",
        "styles.xml",
        "meta.xml",
        "settings.xml",
        "Object 1/content.xml",
    ] {
        assert!(names.iter().any(|n| n == name), "no {name} in {names:?}");
    }
    let styles = String::from_utf8(package::part(&package, "styles.xml").unwrap()).unwrap();
    assert!(styles.contains("<office:master-styles>"), "{styles}");
    let content = String::from_utf8(package::content_xml(&package).unwrap()).unwrap();
    assert!(content.contains("xlink:href=\"./Object 1\""), "{content}");
    assert!(content.contains("<text:note "), "{content}");
    let manifest =
        String::from_utf8(package::part(&package, "META-INF/manifest.xml").unwrap()).unwrap();
    assert!(
        manifest.contains(
            "manifest:full-path=\"Object 1/\" \
             manifest:media-type=\"application/vnd.oasis.opendocument.chart\""
        ),
        "{manifest}"
    );

    let back = convert(&package, Form::Flat).expect("converts back");
    assert_eq!(
        envelope::document_vocabulary(&back),
        envelope::document_vocabulary(&original),
        "{}",
        String::from_utf8_lossy(&back)
    );
}

/// LibreOffice writes an empty `loext:p` before an embedded document, in both forms; the
/// document still moves into its own directory, and the `loext:p` stays.
#[test]
fn an_embedded_document_after_an_empty_element_is_lifted_too() {
    let original = String::from_utf8(flat())
        .unwrap()
        .replacen(
            "<office:document ",
            "<office:document xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\" ",
            1,
        )
        .replace("<draw:object>", "<draw:object><loext:p/>")
        .into_bytes();
    let package = convert(&original, Form::Package).expect("converts");
    assert!(package::part(&package, "Object 1/content.xml").is_some());
    let content = String::from_utf8(package::content_xml(&package).unwrap()).unwrap();
    assert!(
        content.contains("xlink:actuate=\"onLoad\"><loext:p/></draw:object>"),
        "{content}"
    );
    let back = convert(&package, Form::Flat).expect("converts back");
    assert_eq!(
        envelope::document_vocabulary(&back),
        envelope::document_vocabulary(&original),
        "{}",
        String::from_utf8_lossy(&back)
    );
}

#[test]
fn a_picture_in_a_package_is_inlined_into_the_flat_file() {
    let picture = b"\x89PNG not really";
    let bytes = package(&[
        ("mimetype", TEXT),
        (
            "content.xml",
            &content(
                "<text:p><draw:frame><draw:image xlink:href=\"Pictures/a.png\" \
                 xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>\
                 </draw:frame></text:p>",
            ),
        ),
        ("Pictures/a.png", picture),
        ("Thumbnails/thumbnail.png", b"cache"),
    ]);
    let flat = String::from_utf8(convert(&bytes, Form::Flat).expect("converts")).unwrap();
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(picture);
    assert!(
        flat.contains(&format!(
            "<draw:image><office:binary-data>{encoded}</office:binary-data></draw:image>"
        )),
        "{flat}"
    );
    assert!(!flat.contains("xlink:href"), "{flat}");
    assert!(
        flat.contains("office:mimetype=\"application/vnd.oasis.opendocument.text\""),
        "{flat}"
    );
}

#[test]
fn what_a_flat_file_has_no_place_for_is_refused_by_name() {
    let bytes = package(&[
        ("mimetype", TEXT),
        ("content.xml", &content("<text:p/>")),
        ("Basic/Standard/Module1.xml", b"<macro/>"),
    ]);
    match convert(&bytes, Form::Flat) {
        Err(Error::WouldLose(what)) => {
            assert!(
                what[0].starts_with("Basic/Standard/Module1.xml"),
                "{what:?}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn two_parts_declaring_one_font_keep_the_fuller_declaration_or_refuse() {
    let styles = |font: &str| {
        format!(
            "<office:document-styles {NS} office:version=\"1.4\"><office:font-face-decls>\
             {font}</office:font-face-decls></office:document-styles>"
        )
        .into_bytes()
    };
    let with_fonts = |content_font: &str, styles_font: &str| {
        let content = format!(
            "<office:document-content {NS} office:version=\"1.4\"><office:font-face-decls>\
             {content_font}</office:font-face-decls><office:body><office:text/></office:body>\
             </office:document-content>"
        );
        package(&[
            ("mimetype", TEXT),
            ("content.xml", content.as_bytes()),
            ("styles.xml", &styles(styles_font)),
        ])
    };
    // The same font, one spelling escaped, the other saying more about it.
    let fuller = "<style:font-face style:name=\"Sans\" svg:font-family=\"'Sans'\" \
                  style:font-pitch=\"variable\"/>";
    let flat = convert(
        &with_fonts(
            "<style:font-face style:name=\"Sans\" svg:font-family=\"&apos;Sans&apos;\"/>",
            fuller,
        ),
        Form::Flat,
    )
    .expect("one font");
    let flat = String::from_utf8(flat).unwrap();
    assert_eq!(flat.matches("<style:font-face ").count(), 1, "{flat}");
    assert!(flat.contains("style:font-pitch=\"variable\""), "{flat}");

    let clash = with_fonts(
        "<style:font-face style:name=\"Sans\" svg:font-family=\"A\"/>",
        "<style:font-face style:name=\"Sans\" svg:font-family=\"B\"/>",
    );
    assert_matches!(convert(&clash, Form::Flat), Err(Error::WouldLose(_)));
}

#[test]
fn a_document_already_in_the_form_asked_for_is_its_own_bytes() {
    let original = flat();
    assert_eq!(convert(&original, Form::Flat).unwrap(), original);
}

fn would_lose(bytes: &[u8], to: Form) -> Vec<String> {
    match convert(bytes, to) {
        Err(Error::WouldLose(what)) => what,
        other => panic!(
            "{:?}",
            other.map(|b| String::from_utf8_lossy(&b).into_owned())
        ),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// The root's start tag of a document that must be well-formed.
fn root(xml: &str) -> &str {
    let mut reader = quick_xml::Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(e) => panic!("{e}: {xml}"),
        }
    }
    let start = xml.find('<').unwrap();
    let start = if xml[start..].starts_with("<?") {
        start + xml[start..].find("?>").unwrap() + 2
    } else {
        start
    };
    let start = start + xml[start..].find('<').unwrap();
    &xml[start..=start + xml[start..].find('>').unwrap()]
}

/// [`flat`] with its embedded chart's `draw:object` start tag through end tag as `object`.
fn flat_with_object(object: &str) -> Vec<u8> {
    let flat = text(&flat());
    let start = flat.find("<draw:object>").unwrap();
    let end = flat.find("</draw:object>").unwrap() + "</draw:object>".len();
    format!("{}{object}{}", &flat[..start], &flat[end..]).into_bytes()
}

const CHART: &str = "<office:document office:version=\"1.4\" \
    office:mimetype=\"application/vnd.oasis.opendocument.chart\">\
    <office:body><office:chart/></office:body></office:document>";

#[test]
fn a_part_of_no_namespace_a_package_knows_is_refused() {
    let flat = text(&flat()).replace("<office:body>", "<x:extra xmlns:x=\"urn:x\"/><office:body>");
    assert!(would_lose(flat.as_bytes(), Form::Package)[0].starts_with("x:extra"));
}

#[test]
fn a_root_without_xlink_gains_it_for_its_objects() {
    let flat = text(&flat()).replace(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"", "");
    let package = convert(flat.as_bytes(), Form::Package).expect("converts");
    let content = text(&package::content_xml(&package).unwrap());
    let root = root(&content);
    assert!(
        root.ends_with("office:version=\"1.4\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">"),
        "{root}"
    );
}

#[test]
fn whitespace_before_an_embedded_document_is_no_content_but_text_is() {
    let spaced = flat_with_object(&format!("<draw:object>\n  {CHART}\n</draw:object>"));
    let package = convert(&spaced, Form::Package).expect("converts");
    assert!(package::part(&package, "Object 1/content.xml").is_some());

    for held in [
        format!("<draw:object>words{CHART}</draw:object>"),
        format!("<draw:object><x:wrap xmlns:x=\"urn:x\">{CHART}</x:wrap></draw:object>"),
    ] {
        let package = convert(&flat_with_object(&held), Form::Package).expect("converts");
        assert!(
            package::part(&package, "Object 1/content.xml").is_none(),
            "{held}"
        );
    }
}

/// Only the outermost object is lifted; one inside it goes into its own directory, and the next
/// object right after it is lifted as well.
#[test]
fn objects_side_by_side_and_inside_each_other_each_get_a_directory() {
    let inner = CHART.replace(
        "<office:chart/>",
        &format!("<office:chart/><draw:frame><draw:object>{CHART}</draw:object></draw:frame>"),
    );
    let package = convert(
        &flat_with_object(&format!(
            "<draw:object>{inner}</draw:object><draw:object>{CHART}</draw:object>"
        )),
        Form::Package,
    )
    .expect("converts");
    let names = package::entry_names(&package);
    for name in [
        "Object 1/content.xml",
        "Object 1/Object 1/content.xml",
        "Object 2/content.xml",
    ] {
        assert!(names.iter().any(|n| n == name), "no {name} in {names:?}");
    }
    assert!(
        !names.iter().any(|n| n == "Object 3/content.xml"),
        "{names:?}"
    );
}

#[test]
fn an_embedded_document_declares_each_namespace_once() {
    let own = CHART.replacen(
        "<office:document ",
        "<office:document xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" ",
        1,
    );
    let package = convert(
        &flat_with_object(&format!("<draw:object>{own}</draw:object>")),
        Form::Package,
    )
    .expect("converts");
    let chart = text(&package::part(&package, "Object 1/content.xml").unwrap());
    assert_eq!(chart.matches("xmlns:office=").count(), 1, "{chart}");
    assert!(chart.contains("xmlns:draw="), "{chart}");
}

#[test]
fn a_byte_order_mark_moves_nothing_out_of_place() {
    let mut bom = b"\xEF\xBB\xBF".to_vec();
    bom.extend(flat());
    let lifted = convert(&bom, Form::Package).expect("converts");
    let chart = text(&package::part(&lifted, "Object 1/content.xml").unwrap());
    assert!(chart.ends_with("</office:document-content>"), "{chart}");

    let mut with_bom = b"\xEF\xBB\xBF".to_vec();
    with_bom.extend(content(
        "<text:p><draw:frame><draw:image xlink:href=\"Pictures/a.png\"/></draw:frame></text:p>",
    ));
    let bytes = package(&[
        ("mimetype", TEXT),
        ("content.xml", &with_bom),
        ("Pictures/a.png", b"png"),
    ]);
    let flat = text(&convert(&bytes, Form::Flat).expect("converts"));
    assert!(
        flat.contains("<draw:frame><draw:image><office:binary-data>cG5n</office:binary-data></draw:image></draw:frame>"),
        "{flat}"
    );
}

#[test]
fn a_link_to_nothing_in_the_package_is_left_as_it_is() {
    let bytes = package(&[
        ("mimetype", TEXT),
        (
            "content.xml",
            &content(
                "<text:p><draw:frame><draw:image xlink:href=\"Pictures/gone.png\"/></draw:frame></text:p>",
            ),
        ),
    ]);
    let flat = text(&convert(&bytes, Form::Flat).expect("converts"));
    assert!(flat.contains("xlink:href=\"Pictures/gone.png\""), "{flat}");
}

/// A link out of the package is never read from it, even when an entry has its spelling.
#[test]
fn a_link_out_of_the_package_is_never_inlined() {
    for href in ["#a", "/a", "../a", "http://h/a"] {
        let body = format!(
            "<text:p><draw:frame><draw:image xlink:href=\"{href}\"/></draw:frame></text:p>"
        );
        let bytes = package(&[
            ("mimetype", TEXT),
            ("content.xml", &content(&body)),
            (href, b"png"),
        ]);
        assert!(
            would_lose(&bytes, Form::Flat)[0].starts_with(href),
            "{href}"
        );
    }
}

#[test]
fn only_caches_are_let_go() {
    let plain = b"<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
        <rdf:Description rdf:about=\"styles.xml\"><rdf:type rdf:resource=\"http://docs.oasis-open.org/ns/office/1.2/meta/odf#StylesFile\"/>\
        </rdf:Description><rdf:Description rdf:about=\"\" rdf:nodeID=\"n1\"/></rdf:RDF>";
    let bytes = package(&[
        ("mimetype", TEXT),
        ("content.xml", &content("<text:p/>")),
        ("layout-cache", b"x"),
        ("Configurations2/menubar/menubar.xml", b"x"),
        ("a/Configurations2/x", b"x"),
        ("ObjectReplacements/Object 1", b"x"),
        ("a/ObjectReplacements/Object 1", b"x"),
        ("manifest.rdf", plain),
        ("a/manifest.rdf", plain),
    ]);
    convert(&bytes, Form::Flat).expect("all of it is a cache");

    for rdf in [
        &b"<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
           <rdf:Description rdf:about=\"content.xml#id1\"/></rdf:RDF>"[..],
        b"<rdf:RDF><a></b></rdf:RDF>",
    ] {
        let bytes = package(&[
            ("mimetype", TEXT),
            ("content.xml", &content("<text:p/>")),
            ("manifest.rdf", rdf),
        ]);
        assert!(would_lose(&bytes, Form::Flat)[0].starts_with("manifest.rdf"));
    }
}

/// An embedded formula's content is `MathML`, written alone in the object; any other kind of
/// embedded content is refused.
#[test]
fn an_embedded_formula_is_its_math_alone() {
    let math = b"<math:math xmlns:math=\"http://www.w3.org/1998/Math/MathML\"><math:mi>x</math:mi></math:math>";
    let object = |inner: &'static [u8]| {
        package(&[
            ("mimetype", TEXT),
            (
                "content.xml",
                &content("<text:p><draw:frame><draw:object xlink:href=\"./Object 1\"/></draw:frame></text:p>"),
            ),
            ("META-INF/manifest.xml", b"<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\">\
                <manifest:file-entry manifest:full-path=\"Object 1/\" manifest:media-type=\"application/vnd.oasis.opendocument.formula\"/>\
                </manifest:manifest>"),
            ("Object 1/content.xml", inner),
        ])
    };
    let flat = text(&convert(&object(math), Form::Flat).expect("converts"));
    assert!(
        flat.contains(&format!("<draw:object>{}</draw:object>", text(math))),
        "{flat}"
    );
    let odd = object(b"<x:thing xmlns:x=\"urn:x\"/>");
    assert!(would_lose(&odd, Form::Flat)[0].contains("of no ODF kind"));
}

fn two_parts(content_root: &str, styles: &str) -> Vec<u8> {
    package(&[
        ("mimetype", TEXT),
        ("content.xml", content_root.as_bytes()),
        ("styles.xml", styles.as_bytes()),
    ])
}

#[test]
fn a_prefix_two_parts_bind_differently_is_refused() {
    let bytes = two_parts(
        &format!(
            "<office:document-content {NS} xmlns:x=\"urn:a\" office:version=\"1.4\"><office:body><office:text/></office:body></office:document-content>"
        ),
        &format!("<office:document-styles {NS} xmlns:x=\"urn:b\" office:version=\"1.4\"/>"),
    );
    assert!(would_lose(&bytes, Form::Flat)[0].starts_with("xmlns:x"));
}

/// The flat root declares what any part does, once; and the fuller of two declarations of a
/// font wins whichever part holds it.
#[test]
fn the_flat_root_declares_every_parts_namespaces_once() {
    let bytes = two_parts(
        &format!(
            "<office:document-content {NS} office:version=\"1.4\"><office:font-face-decls>\
             <style:font-face style:name=\"Sans\" style:font-pitch=\"variable\"/>\
             </office:font-face-decls><office:automatic-styles>\
             <style:style style:name=\"P1\" style:family=\"paragraph\"/></office:automatic-styles>\
             <office:body><office:text/></office:body></office:document-content>"
        ),
        &format!(
            "<office:document-styles {NS} xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
             office:version=\"1.4\"><office:font-face-decls><style:font-face style:name=\"Sans\"/>\
             </office:font-face-decls><office:styles><style:style style:name=\"S\" \
             fo:color=\"#000000\"/></office:styles></office:document-styles>"
        ),
    );
    let flat = text(&convert(&bytes, Form::Flat).expect("converts"));
    let root = root(&flat);
    assert_eq!(root.matches("xmlns:fo=").count(), 1, "{root}");
    assert_eq!(root.matches("xmlns:office=").count(), 1, "{root}");
    assert!(
        flat.contains(
            "<office:font-face-decls><style:font-face style:name=\"Sans\" \
             style:font-pitch=\"variable\"/></office:font-face-decls>"
        ),
        "{flat}"
    );
    assert!(
        flat.contains("<office:automatic-styles><style:style style:name=\"P1\""),
        "{flat}"
    );
}

/// A `content.xml` whose root is self-closed still has the parts of `styles.xml` put inside it.
#[test]
fn a_self_closed_content_root_still_holds_the_styles() {
    let bytes = two_parts(
        &format!("<office:document-content {NS} office:version=\"1.4\" />"),
        &format!(
            "<office:document-styles {NS} xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
             office:version=\"1.4\"><office:styles/></office:document-styles>"
        ),
    );
    let flat = text(&convert(&bytes, Form::Flat).expect("converts"));
    assert!(
        root(&flat)
            .ends_with("xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\">"),
        "{flat}"
    );
    assert!(
        flat.ends_with("<office:styles/></office:document>"),
        "{flat}"
    );
}
