// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `draw:frame` + `draw:image` (`doc/text-core.md`'s inline table, `doc/odt-format.md`'s
//! "An inserted image is a frame inside a frame") — round-tripped by this crate alone, no
//! LibreOffice required. The nested-frame shape this backs up was measured from a real
//! LibreOffice-authored `.fodt`; the fixture below reproduces it byte for byte rather than
//! inventing a simpler one, because that nesting is exactly what a real document has to
//! survive.

use grind_text::model::{Block, BlockKind, Document, Run};
use grind_text::{Form, odf};
use std::assert_matches;

/// Sixteen bytes is not a real JPEG, and does not need to be — nothing in the ODF schema or
/// this crate looks inside `office:binary-data`, only base64-decodes it. What must round-trip
/// is the bytes, not a decodable image.
const PIXELS: &[u8] = b"not-a-real-jpeg!";

/// The exact shape `doc/odt-format.md` measured from LibreOffice's own Insert Image: an outer
/// `draw:frame` (anchored `char`, width only) wrapping a `draw:text-box` wrapping a `text:p`
/// holding a second, inner frame (anchored `paragraph`, width *and* height) around the image.
fn nested_frame_fodt(base64: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
  xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  office:mimetype="application/vnd.oasis.opendocument.text">
  <office:body><office:text>
    <text:p text:style-name="P1">
     <draw:frame draw:name="Frame1" text:anchor-type="char" svg:width="13.229cm">
      <draw:text-box fo:min-height="13.229cm">
       <text:p text:style-name="Figure">
        <draw:frame draw:name="Image1" text:anchor-type="paragraph"
                    svg:width="13.229cm" svg:height="9.912cm">
         <draw:image draw:mime-type="image/jpeg">
          <office:binary-data>{base64}</office:binary-data>
         </draw:image>
        </draw:frame>
       </text:p>
      </draw:text-box>
     </draw:frame>
    </text:p>
  </office:text></office:body>
</office:document>"#
    )
}

fn image_run(doc: &Document) -> &Run {
    doc.blocks[0]
        .runs
        .iter()
        .find(|r| matches!(r, Run::Image { .. }))
        .expect("an image run")
}

#[test]
fn a_nested_frame_reads_as_one_image_sized_from_both_frames() {
    use base64::Engine as _;
    let base64 = base64::engine::general_purpose::STANDARD.encode(PIXELS);
    let bytes = nested_frame_fodt(&base64).into_bytes();
    let doc = odf::read(&bytes).expect("parses");

    assert_eq!(
        doc.blocks.len(),
        1,
        "the text-box's own paragraph is not a block"
    );
    let Run::Image {
        mime,
        data,
        width,
        height,
        anchor,
        ..
    } = image_run(&doc)
    else {
        unreachable!()
    };
    assert_eq!(mime, "image/jpeg");
    // The **outermost** frame's anchor — `char` here, where the inner says `paragraph` — as the
    // outermost frame's size wins: it is the frame the document anchored, the inner one
    // LibreOffice's resizing wrapper. It decides where the picture sits (`Run::Image::anchor`),
    // and loop C caught it being lost.
    assert_eq!(anchor.as_deref(), Some("char"));
    assert_eq!(data, PIXELS);
    // The outer frame's width wins; it had no height, so the inner frame's fills in.
    assert_eq!(width.as_deref(), Some("13.229cm"));
    assert_eq!(height.as_deref(), Some("9.912cm"));
}

#[test]
fn an_unedited_nested_frame_survives_byte_for_byte() {
    use base64::Engine as _;
    let base64 = base64::engine::general_purpose::STANDARD.encode(PIXELS);
    let bytes = nested_frame_fodt(&base64).into_bytes();
    let doc = odf::read(&bytes).expect("parses");

    // R6: nothing here was edited, so the splice puts the original element — nested frame,
    // text-box and all — straight back rather than regenerating the simpler shape.
    let out = odf::write(&doc, Form::Flat).expect("writes");
    assert_eq!(
        out, bytes,
        "an unedited image keeps its original XML exactly"
    );
}

#[test]
fn a_regenerated_document_writes_the_flat_shape_and_reads_it_back() {
    // No text-box, no nesting: R3's rule applied to a new element. Built directly rather
    // than read, so this is the *regenerate* path (nothing to splice against). `empty` rather
    // than `new`, so the document is this one block and not it plus a new document's paragraph.
    let mut doc = Document::empty();
    let id = doc.next_id();
    let mut block = Block::new(id, BlockKind::Paragraph);
    block.runs.push(Run::Image {
        mime: "image/png".to_owned(),
        data: PIXELS.to_vec(),
        width: Some("5cm".to_owned()),
        height: Some("5cm".to_owned()),
        anchor: None,
        title: Some("A <square>".to_owned()),
        description: Some("Black & white".to_owned()),
    });
    doc.blocks.push(block);

    for form in [Form::Flat, Form::Package] {
        let bytes = odf::write(&doc, form).expect("writes");
        let reread = odf::read(&bytes).expect("reads it back");
        let Run::Image {
            mime,
            data,
            width,
            height,
            anchor,
            title,
            description,
        } = image_run(&reread)
        else {
            unreachable!()
        };
        assert_eq!(mime, "image/png");
        // An image with no anchor of its own is written as a character of its line,
        // which LibreOffice gives room — so it comes back saying so.
        assert_eq!(anchor.as_deref(), Some("as-char"));
        assert_eq!(data, PIXELS);
        assert_eq!(width.as_deref(), Some("5cm"));
        assert_eq!(height.as_deref(), Some("5cm"));
        // The alternative text, escaped on the way out and back as it was.
        assert_eq!(title.as_deref(), Some("A <square>"));
        assert_eq!(description.as_deref(), Some("Black & white"));
    }
}

/// A frame with no image inside it — `draw:object`, a plain shape, an empty caption someone
/// left behind — contributes nothing rather than an image with no bytes. Silent, the way any
/// other unmodelled element is (§8's default-ignore), and the paragraph around it still
/// survives whole through R6 if it is never edited.
#[test]
fn a_frame_with_no_image_inside_it_is_simply_not_a_run() {
    let bytes = br#"<?xml version="1.0"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
  office:mimetype="application/vnd.oasis.opendocument.text">
  <office:body><office:text>
    <text:p><draw:frame draw:name="Empty"/></text:p>
  </office:text></office:body>
</office:document>"#;
    let doc = odf::read(bytes).expect("parses");
    assert_eq!(doc.blocks.len(), 1);
    assert!(doc.blocks[0].runs.is_empty(), "{:?}", doc.blocks[0].runs);
}

/// [`nested_frame_fodt`] plus the caption LibreOffice's own Insert Image dialog writes after
/// the inner frame, inside the same `text:box`-nested paragraph: plain text, a `text:sequence`
/// field (rng:8655) standing for the figure number, and more plain text.
fn captioned_frame_fodt(base64: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
  xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  office:mimetype="application/vnd.oasis.opendocument.text">
  <office:body><office:text><text:p text:style-name="P1"><draw:frame draw:name="Frame1" text:anchor-type="char" svg:width="13.229cm"><draw:text-box fo:min-height="13.229cm"><text:p text:style-name="Figure"><draw:frame draw:name="Image1" text:anchor-type="paragraph" svg:width="13.229cm" svg:height="9.912cm"><draw:image draw:mime-type="image/jpeg"><office:binary-data>{base64}</office:binary-data></draw:image></draw:frame>Figure <text:sequence text:ref-name="refFigure0" text:name="Figure" text:formula="ooow:Figure+1" style:num-format="1">1</text:sequence>: a photograph.</text:p></draw:text-box></draw:frame></text:p></office:text></office:body>
</office:document>"#
    )
}

/// The caption text lands as a second run, *after* the image — `doc/text-shell.md`'s "Images"
/// row and the real `Earthrise.fodt` this shape was measured from both show a picture that is
/// captioned rather than bare, and dropping that text silently (as an earlier build did) is
/// the bug this pins.
#[test]
fn a_captioned_frame_reads_the_caption_as_a_run_after_the_image() {
    use base64::Engine as _;
    let base64 = base64::engine::general_purpose::STANDARD.encode(PIXELS);
    let bytes = captioned_frame_fodt(&base64).into_bytes();
    let doc = odf::read(&bytes).expect("parses");

    assert_eq!(doc.blocks.len(), 1);
    let runs = &doc.blocks[0].runs;
    assert_eq!(runs.len(), 2, "the image, then its caption");
    assert_matches!(runs[0], Run::Image { .. });
    assert_eq!(
        runs[1].text(),
        "Figure 1: a photograph.",
        "the sequence field's own text (\"1\") survives alongside the plain text around it"
    );
}

/// An unedited captioned frame still splices byte for byte — the caption run does not turn
/// into a reason to regenerate any more than the image run already wasn't one.
#[test]
fn an_unedited_captioned_frame_survives_byte_for_byte() {
    use base64::Engine as _;
    let base64 = base64::engine::general_purpose::STANDARD.encode(PIXELS);
    let bytes = captioned_frame_fodt(&base64).into_bytes();
    let doc = odf::read(&bytes).expect("parses");
    let out = odf::write(&doc, Form::Flat).expect("writes");
    assert_eq!(out, bytes);
}

/// The package form's other choice for a picture (rng:1621's `common-draw-data-attlist`): a
/// separate part in the zip, referenced by `xlink:href` rather than embedded as base64 — what
/// LibreOffice actually writes into a `.odt`, as opposed to the `.fodt` fixtures above. Built as
/// a real zip rather than vendoring one, since the shape under test is entirely the packaging.
#[test]
fn a_package_form_image_is_resolved_against_its_own_part() {
    let content = br#"<?xml version="1.0"?>
<office:document-content
  xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
  xmlns:xlink="http://www.w3.org/1999/xlink"
  office:version="1.4">
  <office:body><office:text>
    <text:p><draw:frame draw:name="Image1">
      <draw:image xlink:href="Pictures/pic.jpg" xlink:type="simple" xlink:show="embed"
                  xlink:actuate="onLoad" draw:mime-type="image/jpeg"/>
    </draw:frame></text:p>
  </office:text></office:body>
</office:document-content>"#;

    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("mimetype", stored).expect("mimetype entry");
    std::io::Write::write_all(&mut zip, b"application/vnd.oasis.opendocument.text")
        .expect("mimetype bytes");
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("content.xml", deflated)
        .expect("content.xml entry");
    std::io::Write::write_all(&mut zip, content).expect("content.xml bytes");
    zip.start_file("Pictures/pic.jpg", deflated)
        .expect("picture entry");
    std::io::Write::write_all(&mut zip, PIXELS).expect("picture bytes");
    let bytes = zip.finish().expect("finishes").into_inner();

    let doc = odf::read(&bytes).expect("parses");
    let Run::Image { mime, data, .. } = image_run(&doc) else {
        unreachable!()
    };
    assert_eq!(mime, "image/jpeg");
    assert_eq!(
        data, PIXELS,
        "the referenced part's own bytes, not empty ones"
    );
}

/// A picture whose frame states no `draw:mime-type` — odfpy writes none — is typed by its own
/// bytes (`picture::mime`), PNG and SVG alike, rather than dropped.
#[test]
fn a_picture_with_no_mime_type_is_typed_by_its_bytes() {
    let content = br#"<?xml version="1.0"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
  xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
  xmlns:xlink="http://www.w3.org/1999/xlink" office:version="1.2">
  <office:body><office:text>
    <text:p><draw:frame svg:width="2in" svg:height="1in"><draw:image xlink:href="Pictures/a.png"/></draw:frame></text:p>
    <text:p><draw:frame svg:width="2in" svg:height="1in"><draw:image xlink:href="Pictures/b.svg"/></draw:frame></text:p>
  </office:text></office:body>
</office:document-content>"#;
    let svg =
        br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"/>"#;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("mimetype", stored).unwrap();
    std::io::Write::write_all(&mut zip, b"application/vnd.oasis.opendocument.text").unwrap();
    for (name, bytes) in [
        ("content.xml", &content[..]),
        ("Pictures/a.png", b"\x89PNG\r\n\x1a\nrest"),
        ("Pictures/b.svg", &svg[..]),
    ] {
        zip.start_file(name, stored).unwrap();
        std::io::Write::write_all(&mut zip, bytes).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let doc = odf::read(&bytes).expect("parses");
    let mimes: Vec<String> = doc
        .blocks
        .iter()
        .flat_map(|block| &block.runs)
        .filter_map(|run| match run {
            Run::Image { mime, .. } => Some(mime.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(mimes, vec!["image/png", "image/svg+xml"]);
}

/// Alternative text on a picture that was inserted with no size: the file declared `draw:` for
/// the frame and never needed `svg:`, so a splice of the frame's first `svg:title` would name a
/// prefix nothing binds — and the writer refuses to write that rather than writing it.
#[test]
fn alt_text_on_a_sizeless_picture_survives_a_save() {
    use grind_text::{App, Caret};
    let png = b"\x89PNG\r\n\x1a\n-pixels-".to_vec();
    let app = App::new();
    let at = Caret {
        block: 0,
        offset: 0,
    };
    app.insert_image(at, "image/png".to_owned(), png, None, None)
        .unwrap();
    for form in [Form::Flat, Form::Package] {
        let saved = app.save_bytes(form).unwrap();
        let reopened = App::new();
        reopened.open_bytes("x", &saved).unwrap();
        reopened
            .set_image_alt(at, Some("Logo".to_owned()), Some("A square".to_owned()))
            .unwrap();
        let again = reopened.save_bytes(form).expect("writes");
        let doc = odf::read(&again).expect("reads it back");
        let Run::Image {
            title, description, ..
        } = image_run(&doc)
        else {
            unreachable!()
        };
        assert_eq!(title.as_deref(), Some("Logo"), "{form:?}");
        assert_eq!(description.as_deref(), Some("A square"), "{form:?}");
    }
}

/// Alternative text goes on a picture and nowhere else.
#[test]
fn alt_text_wants_a_picture_at_the_caret() {
    use grind_text::{App, Caret};
    let app = App::new();
    app.insert_text(
        Caret {
            block: 0,
            offset: 0,
        },
        "words",
    )
    .unwrap();
    let at = Caret {
        block: 0,
        offset: 1,
    };
    assert!(app.set_image_alt(at, Some("x".to_owned()), None).is_err());
}

/// A picture made a link — `draw:a` round the inner frame, as the Calc Guide links one to the
/// workbook it shows — still reads as the picture, with its caption.
#[test]
fn a_linked_picture_in_a_captioned_frame_is_still_the_picture() {
    use base64::Engine as _;
    let base64 = base64::engine::general_purpose::STANDARD.encode(PIXELS);
    let bytes = format!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
  xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
  xmlns:xlink="http://www.w3.org/1999/xlink"
  office:mimetype="application/vnd.oasis.opendocument.text">
  <office:body><office:text>
    <text:p><draw:frame text:anchor-type="as-char"><draw:text-box>
      <text:p><draw:a xlink:type="simple" xlink:href="https://example.invalid/book.ods"><draw:frame text:anchor-type="as-char" svg:width="8cm" svg:height="4cm"><draw:image draw:mime-type="image/png"><office:binary-data>{base64}</office:binary-data></draw:image></draw:frame></draw:a></text:p>
      <text:p>Figure 1: A linked picture</text:p>
    </draw:text-box></draw:frame></text:p>
  </office:text></office:body>
</office:document>"#
    );
    let doc = odf::read(bytes.as_bytes()).expect("parses");
    let Run::Image { data, .. } = image_run(&doc) else {
        unreachable!()
    };
    assert_eq!(data, PIXELS);
    let caption: String = doc.blocks[0]
        .runs
        .iter()
        .filter_map(|run| match run {
            Run::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(caption, "Figure 1: A linked picture");
}

/// A PNG header saying `width` × `height` pixels, which is all a size is read from.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    data.extend_from_slice(&width.to_be_bytes());
    data.extend_from_slice(&height.to_be_bytes());
    data
}

/// A picture inserted without a size is given its own, 96 pixels to the inch, since a frame
/// that states none is a 16 pt square to LibreOffice (`doc/odt-format.md` §5c fact 50) — and
/// no wider than the page's text, keeping its shape.
#[test]
fn an_inserted_picture_states_its_own_size() {
    let size = |data: Vec<u8>, stated: Option<&str>| {
        let app = grind_text::App::new();
        let at = grind_text::Caret {
            block: 0,
            offset: 0,
        };
        app.insert_image(
            at,
            "image/png".into(),
            data,
            stated.map(str::to_owned),
            None,
        )
        .unwrap();
        let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
        let frame = saved.split("<draw:frame").nth(1).expect("a frame");
        frame.split('>').next().unwrap().to_owned()
    };
    assert_eq!(
        size(png(200, 100), None),
        r#" text:anchor-type="as-char" svg:width="52.917mm" svg:height="26.458mm""#
    );
    // A4 with 2 cm margins leaves 17 cm.
    assert_eq!(
        size(png(4000, 1000), None),
        r#" text:anchor-type="as-char" svg:width="170.000mm" svg:height="42.500mm""#
    );
    assert_eq!(
        size(png(200, 100), Some("3cm")),
        r#" text:anchor-type="as-char" svg:width="3cm""#,
        "what the caller states is kept"
    );
    assert_eq!(
        size(PIXELS.to_vec(), None),
        r#" text:anchor-type="as-char""#,
        "bytes that say no size get none"
    );
}

/// The picture at `at` as the viewport shows it.
fn picture(app: &grind_text::App, block: usize) -> grind_text::ImageView {
    let view = app.get_viewport(block..block + 1);
    let block = view.iter().next().expect("the block");
    block
        .runs
        .iter()
        .find_map(|run| run.image.clone())
        .expect("a picture")
}

/// Replacing a picture keeps its width, its anchor and its alternative text, takes its height
/// from the new picture's shape so nothing is stretched, and is one undo step.
#[test]
fn a_replaced_picture_keeps_its_width_and_takes_its_new_shape() {
    use grind_text::{App, Caret};
    let app = App::new();
    let at = Caret {
        block: 0,
        offset: 0,
    };
    app.insert_image(
        at,
        "image/png".into(),
        png(200, 100),
        Some("80mm".into()),
        Some("40mm".into()),
    )
    .unwrap();
    app.set_image_alt(at, Some("Logo".into()), None).unwrap();
    app.replace_image(at, "image/png".into(), png(100, 100))
        .unwrap();
    let replaced = picture(&app, 0);
    assert_eq!(replaced.data, png(100, 100));
    assert_eq!(replaced.width.as_deref(), Some("80.000mm"));
    assert_eq!(replaced.height.as_deref(), Some("80.000mm"), "square now");
    assert_eq!(replaced.title.as_deref(), Some("Logo"));
    app.undo();
    assert_eq!(picture(&app, 0).data, png(200, 100), "one undo step");

    // Saved and read back, the new picture is what the file holds.
    app.redo();
    let saved = app.save_bytes(Form::Flat).unwrap();
    let doc = odf::read(&saved).expect("reads it back");
    let Run::Image {
        data, width, title, ..
    } = image_run(&doc)
    else {
        unreachable!()
    };
    assert_eq!(data, &png(100, 100));
    assert_eq!(width.as_deref(), Some("80.000mm"));
    assert_eq!(title.as_deref(), Some("Logo"));
}

/// A picture whose shape cannot be read keeps the size the old one had; one with no size gets
/// the size an insert would give it.
#[test]
fn a_replacement_of_unknown_shape_keeps_the_old_size() {
    use grind_text::{App, Caret};
    let at = Caret {
        block: 0,
        offset: 0,
    };
    let app = App::new();
    app.insert_image(
        at,
        "image/png".into(),
        png(200, 100),
        Some("6cm".into()),
        Some("3cm".into()),
    )
    .unwrap();
    app.replace_image(at, "image/jpeg".into(), PIXELS.to_vec())
        .unwrap();
    let kept = picture(&app, 0);
    assert_eq!(
        (kept.width.as_deref(), kept.height.as_deref()),
        (Some("6cm"), Some("3cm"))
    );
    app.replace_image(at, "image/png".into(), png(200, 100))
        .unwrap();
    assert_eq!(picture(&app, 0).height.as_deref(), Some("30.000mm"));

    // With no size at all, the new one's own, no wider than the text.
    let app = App::new();
    app.insert_image(at, "image/jpeg".into(), PIXELS.to_vec(), None, None)
        .unwrap();
    assert_eq!(picture(&app, 0).width, None);
    app.replace_image(at, "image/png".into(), png(3000, 10))
        .unwrap();
    let measure = grind_core::page::PageGeometry::default().text_width();
    assert_eq!(
        picture(&app, 0).width,
        Some(grind_core::style::mm_length(measure))
    );
}

/// Replacing wants a picture at the caret, as alt text does.
#[test]
fn replacing_wants_a_picture_at_the_caret() {
    use grind_text::{App, Caret};
    let app = App::new();
    let at = Caret {
        block: 0,
        offset: 0,
    };
    app.insert_text(at, "words").unwrap();
    assert!(
        app.replace_image(at, "image/png".into(), png(1, 1))
            .is_err()
    );
}

/// Where every picture is, by block and offset, and each block's text.
fn pictures(app: &grind_text::App) -> (Vec<(usize, usize)>, Vec<String>) {
    let view = app.get_viewport(0..app.block_count());
    let found = view
        .iter()
        .flat_map(|block| {
            block
                .runs
                .iter()
                .filter(|run| run.image.is_some())
                .map(|run| (block.index, run.start))
        })
        .collect();
    (found, view.iter().map(|block| block.text.clone()).collect())
}

/// A picture alone in its paragraph, dragged into the middle of another: the paragraph it
/// leaves goes too, and one undo puts both back.
#[test]
fn moving_a_picture_takes_its_empty_paragraph_along_and_undoes_in_one() {
    use grind_text::{App, Caret};
    let caret = |block, offset| Caret { block, offset };
    let app = App::new();
    app.insert_text(caret(0, 0), "first").unwrap();
    app.split_block(caret(0, 5)).unwrap();
    app.split_block(caret(1, 0)).unwrap();
    app.insert_text(caret(2, 0), "third").unwrap();
    app.insert_image(
        caret(1, 0),
        "image/png".to_owned(),
        b"png".to_vec(),
        None,
        None,
    )
    .unwrap();
    let before = pictures(&app);
    assert_eq!(before.0, [(1, 0)]);

    let now = app.move_image(caret(1, 0), caret(2, 2)).unwrap();
    assert_eq!(now, caret(1, 2));
    let (found, texts) = pictures(&app);
    assert_eq!(found, [(1, 2)]);
    assert_eq!(texts, ["first", "th\u{fffc}ird"]);

    assert!(app.undo());
    assert_eq!(pictures(&app), before);
}

/// Within one paragraph, later in it: the picture's own character no longer counts.
#[test]
fn moving_a_picture_along_its_own_line() {
    use grind_text::{App, Caret};
    let caret = |offset| Caret { block: 0, offset };
    let app = App::new();
    app.insert_text(caret(0), "abcd").unwrap();
    app.insert_image(
        caret(1),
        "image/png".to_owned(),
        b"png".to_vec(),
        None,
        None,
    )
    .unwrap();
    assert_eq!(app.move_image(caret(1), caret(4)).unwrap(), caret(3));
    assert_eq!(pictures(&app).1, ["abc\u{fffc}d"]);
    assert!(
        app.move_image(caret(0), caret(2)).is_err(),
        "no picture at p1+0"
    );
    assert_eq!(
        app.move_image(caret(3), caret(3)).unwrap(),
        caret(3),
        "onto itself"
    );
    assert_eq!(pictures(&app).1, ["abc\u{fffc}d"]);
}

/// Only an empty paragraph goes with the picture: words stay, and so does a heading.
#[test]
fn moving_a_picture_leaves_a_block_that_is_more_than_it() {
    use grind_text::{App, BlockKind, Caret};
    let caret = |block, offset| Caret { block, offset };
    let app = App::new();
    app.insert_text(caret(0, 0), "words").unwrap();
    app.split_block(caret(0, 5)).unwrap();
    app.split_block(caret(1, 0)).unwrap();
    app.set_kind(1, BlockKind::Heading { level: 2 }).unwrap();
    for at in [caret(0, 5), caret(1, 0)] {
        app.insert_image(at, "image/png".to_owned(), b"png".to_vec(), None, None)
            .unwrap();
    }
    app.move_image(caret(0, 5), caret(2, 0)).unwrap();
    app.move_image(caret(1, 0), caret(2, 0)).unwrap();
    let (found, texts) = pictures(&app);
    assert_eq!(found, [(2, 0), (2, 1)]);
    assert_eq!(texts[..2], ["words", ""]);
}

/// A new size is two lengths, written as given; anything else is refused and changes nothing.
#[test]
fn resizing_a_picture() {
    use grind_text::{App, Caret};
    let at = Caret {
        block: 0,
        offset: 0,
    };
    let app = App::new();
    app.insert_image(at, "image/png".to_owned(), b"png".to_vec(), None, None)
        .unwrap();
    app.resize_image(at, "4cm".to_owned(), "3cm".to_owned())
        .unwrap();
    let image = |app: &App| {
        let view = app.get_viewport(0..1);
        let image = view.get(0).unwrap().runs[0].image.clone().unwrap();
        (image.width, image.height)
    };
    assert_eq!(image(&app), (Some("4cm".into()), Some("3cm".into())));
    assert!(app.resize_image(at, "wide".into(), "3cm".into()).is_err());
    assert!(app.resize_image(at, "0cm".into(), "3cm".into()).is_err());
    assert_eq!(image(&app), (Some("4cm".into()), Some("3cm".into())));
}

/// What a picture looks like — cut, seated in its line — follows it into the paragraph a split
/// or a join moves it to, as saving and opening again says.
#[test]
fn a_pictures_look_moves_with_it() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    let doc = format!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.text">
        <office:automatic-styles>
          <style:style style:name="fr1" style:family="graphic"><style:graphic-properties style:vertical-pos="middle" style:vertical-rel="text" fo:clip="rect(0.1cm, 0cm, 0.2cm, 0cm)"/></style:style>
        </office:automatic-styles>
        <office:body><office:text><text:p>Before and <draw:frame draw:style-name="fr1" text:anchor-type="as-char" svg:width="2cm" svg:height="1cm"><draw:image><office:binary-data>{png}</office:binary-data></draw:image></draw:frame> after.</text:p><text:p>Next.</text:p></office:text></office:body></office:document>"#
    );
    let looks = |app: &grind_text::App| -> Vec<_> {
        app.get_viewport(0..app.block_count())
            .iter()
            .flat_map(|view| {
                view.runs.iter().filter_map(move |run| {
                    let image = run.image.as_ref()?;
                    Some((view.index, image.crop.clone(), image.seat))
                })
            })
            .collect()
    };
    let reopened = |app: &grind_text::App| {
        let again = grind_text::App::new();
        again
            .open_bytes("again.fodt", &app.save_bytes(Form::Flat).unwrap())
            .unwrap();
        looks(&again)
    };
    let app = grind_text::App::new();
    app.open_bytes("look.fodt", doc.as_bytes()).unwrap();
    let read = looks(&app);
    assert!(read[0].1.is_some(), "cut: {read:?}");
    assert_eq!(read[0].2, Some(grind_text::picture::Seat::MiddleOfText));

    app.split_block(grind_text::Caret {
        block: 0,
        offset: 4,
    })
    .unwrap();
    assert_eq!(looks(&app), [(1, read[0].1.clone(), read[0].2)]);
    assert_eq!(looks(&app), reopened(&app));

    // Into a paragraph the file did not have.
    let app = grind_text::App::new();
    app.open_bytes("look.fodt", doc.as_bytes()).unwrap();
    app.insert(0, BlockKind::Paragraph, "New first.").unwrap();
    app.join_block(0).unwrap();
    assert_eq!(looks(&app), [(0, read[0].1.clone(), read[0].2)]);
    assert_eq!(looks(&app), reopened(&app));
}

/// A picture whose frame holds its caption: the caption reads as text after the picture, and a
/// paragraph edited around it writes the file's own frame, caption and all, once.
#[test]
fn a_captioned_picture_keeps_one_caption_when_its_paragraph_is_edited() {
    use base64::Engine as _;
    let base64 = base64::engine::general_purpose::STANDARD.encode(PIXELS);
    // The second caption is in two runs, a bookmark between them.
    for caption in [
        "Figure <text:sequence text:name=\"Figure\">1</text:sequence>: a rake",
        "Figure <text:bookmark text:name=\"fig\"/>1: a rake",
    ] {
        let bytes = format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text><text:p><draw:frame draw:name="Frame1" text:anchor-type="char" svg:width="4cm"><draw:text-box><text:p text:style-name="Figure"><draw:frame draw:name="Image1" svg:width="4cm" svg:height="3cm"><draw:image draw:mime-type="image/jpeg"><office:binary-data>{base64}</office:binary-data></draw:image></draw:frame>{caption}</text:p></draw:text-box></draw:frame></text:p></office:text></office:body></office:document>"#
        )
        .into_bytes();
        let app = grind_text::App::new();
        app.open_bytes("captioned.fodt", &bytes).unwrap();
        let text =
            |app: &grind_text::App| app.get_viewport(0..1).iter().next().unwrap().text.clone();
        assert_eq!(text(&app), "\u{fffc}Figure 1: a rake");
        app.insert_text(
            grind_text::Caret {
                block: 0,
                offset: 0,
            },
            "See ",
        )
        .unwrap();
        app.insert_text(
            grind_text::Caret {
                block: 0,
                offset: 21,
            },
            " here",
        )
        .unwrap();
        let saved = app.save_bytes(Form::Flat).unwrap();
        let again = grind_text::App::new();
        again.open_bytes("again.fodt", &saved).unwrap();
        assert_eq!(
            text(&again),
            "See \u{fffc}Figure 1: a rake here",
            "{caption}"
        );
        let saved = String::from_utf8(saved).unwrap();
        assert_eq!(saved.matches(": a rake").count(), 1, "{saved}");
    }
}

/// Text after a captioned picture in other formatting is its own run: the caption is skipped once
/// and that text written whole.
#[test]
fn the_text_after_a_caption_is_written_whole() {
    use base64::Engine as _;
    let base64 = base64::engine::general_purpose::STANDARD.encode(PIXELS);
    let bytes = format!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.text"><office:automatic-styles><style:style style:name="T1" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style></office:automatic-styles><office:body><office:text><text:p><draw:frame draw:name="Frame1" text:anchor-type="char" svg:width="4cm"><draw:text-box><text:p text:style-name="Figure"><draw:frame draw:name="Image1" svg:width="4cm" svg:height="3cm"><draw:image draw:mime-type="image/jpeg"><office:binary-data>{base64}</office:binary-data></draw:image></draw:frame>Figure 1: a rake</text:p></draw:text-box></draw:frame><text:span text:style-name="T1"> and more</text:span></text:p></office:text></office:body></office:document>"#
    );
    let app = grind_text::App::new();
    app.open_bytes("captioned.fodt", bytes.as_bytes()).unwrap();
    app.insert_text(
        grind_text::Caret {
            block: 0,
            offset: 0,
        },
        "See ",
    )
    .unwrap();
    let saved = app.save_bytes(Form::Flat).unwrap();
    let again = grind_text::App::new();
    again.open_bytes("again.fodt", &saved).unwrap();
    let text = again.get_viewport(0..1).iter().next().unwrap().text.clone();
    assert_eq!(text, "See \u{fffc}Figure 1: a rake and more");
}

/// A picture the file shows in several places takes its look into a paragraph an edit made when
/// every place showed it alike, and none when they differ.
#[test]
fn a_picture_shown_alike_everywhere_keeps_its_look_when_split_off() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    let doc = |second: &str| {
        format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.text">
        <office:automatic-styles>
          <style:style style:name="fr1" style:family="graphic"><style:graphic-properties fo:clip="rect(0.1cm, 0cm, 0.2cm, 0cm)"/></style:style>
          <style:style style:name="fr2" style:family="graphic"><style:graphic-properties fo:clip="rect(0.3cm, 0cm, 0cm, 0cm)"/></style:style>
        </office:automatic-styles>
        <office:body><office:text><text:p>Before <draw:frame draw:style-name="fr1" text:anchor-type="as-char" svg:width="2cm" svg:height="1cm"><draw:image><office:binary-data>{png}</office:binary-data></draw:image></draw:frame></text:p><text:p><draw:frame draw:style-name="{second}" text:anchor-type="as-char" svg:width="2cm" svg:height="1cm"><draw:image><office:binary-data>{png}</office:binary-data></draw:image></draw:frame></text:p></office:text></office:body></office:document>"#
        )
    };
    let split_crop = |second: &str| {
        let app = grind_text::App::new();
        app.open_bytes("twice.fodt", doc(second).as_bytes())
            .unwrap();
        app.split_block(grind_text::Caret {
            block: 0,
            offset: 4,
        })
        .unwrap();
        let view = app.get_viewport(1..2);
        let block = view.iter().next().unwrap();
        block
            .runs
            .iter()
            .find_map(|run| run.image.as_ref())
            .unwrap()
            .crop
            .clone()
    };
    assert!(split_crop("fr1").is_some(), "shown alike");
    assert!(split_crop("fr2").is_none(), "shown two ways");
}

/// The `draw:frame` opening tags `app` writes.
fn frames(app: &grind_text::App) -> Vec<String> {
    let flat = app.save_bytes(Form::Flat).unwrap();
    let flat = String::from_utf8(flat).unwrap();
    flat.split("<draw:frame")
        .skip(1)
        .map(|frame| frame.split('>').next().unwrap().trim().to_owned())
        .collect()
}

/// Pictures side by side in a table are as wide as their columns, however they came there, and
/// stand in their line, where LibreOffice gives them room.
#[test]
fn pictures_in_a_table_fit_their_columns() {
    use grind_text::{App, Caret, commonmark};

    let measure = grind_core::page::PageGeometry::default().text_width();
    let fits = |frames: &[String]| {
        assert_eq!(frames.len(), 2, "{frames:?}");
        for frame in frames {
            assert!(frame.contains(r#"text:anchor-type="as-char""#), "{frame}");
            let width = frame.split("svg:width=\"").nth(1).unwrap();
            let width = width.split('"').next().unwrap();
            let width = grind_core::style::length_mm(width).unwrap();
            assert!((width - (measure / 2.0 - 2.0)).abs() < 0.1, "{width}");
        }
    };

    let app = App::new();
    grind_text::table::insert_below(&app, 0, 1, 2).unwrap();
    let cells: Vec<usize> = (0..app.block_count())
        .filter(|&block| app.table(block).is_some())
        .collect();
    for &block in &cells {
        let at = Caret { block, offset: 0 };
        app.insert_image(at, "image/png".to_owned(), png(4000, 1000), None, None)
            .unwrap();
    }
    fits(&frames(&app));

    let markdown = "| One | Two |\n| --- | --- |\n| ![](a.png) | ![](b.png) |\n";
    let resolve = |_: &str| Some(png(4000, 1000));
    let app = App::new();
    app.import_markdown(0, markdown, &resolve).unwrap();
    fits(&frames(&app));

    let doc = commonmark::document(markdown, &resolve);
    let bytes = grind_text::write_bytes(&doc, Form::Flat).unwrap();
    let app = App::new();
    app.open_bytes("made.fodt", &bytes).unwrap();
    fits(&frames(&app));
}
