// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `read_bytes_in_turns` reads what `read_bytes` does, however often it is made to wait.

use std::pin::pin;
use std::task::{Context, Poll, Waker};

use grind_sheet::{Document, Form, Pos};

/// Read `bytes`, sent away at every pause; the document and how many pauses there were.
fn in_turns(bytes: &[u8]) -> (grind_sheet::Result<Document>, usize) {
    let mut pauses = 0;
    let mut pause = async || {
        pauses += 1;
        let mut waited = false;
        std::future::poll_fn(|_| {
            if std::mem::replace(&mut waited, true) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    };
    let read = {
        let mut reading = pin!(grind_sheet::read_bytes_in_turns("", bytes, &mut pause));
        loop {
            let polled = reading
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()));
            if let Poll::Ready(read) = polled {
                break read;
            }
        }
    };
    (read, pauses)
}

fn same(name: &str, bytes: &[u8]) -> usize {
    let (read, pauses) = in_turns(bytes);
    let (read, whole) = (read.unwrap(), grind_sheet::read_bytes("", bytes).unwrap());
    for form in [Form::Flat, Form::Package, Form::Projection] {
        let saved = |doc| grind_sheet::write_bytes(doc, form).map_err(|error| error.to_string());
        assert!(saved(&read) == saved(&whole), "{name} as {form:?}");
    }
    pauses
}

#[test]
fn a_document_read_in_turns_is_the_same() {
    let kb = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/kb");
    let mut files = 0;
    for entry in std::fs::read_dir(kb).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "ods" || e == "fods") {
            files += 1;
            same(&path.display().to_string(), &std::fs::read(&path).unwrap());
        }
    }
    assert!(files >= 8, "{files} files");

    let app = grind_sheet::App::new();
    for row in 0..3000 {
        app.set_cell(0, Pos::new(row, 0), f64::from(row)).unwrap();
    }
    for form in [Form::Flat, Form::Package] {
        let pauses = same("three thousand rows", &app.save_bytes(form).unwrap());
        assert!(pauses > 10, "{pauses} pauses");
    }
    same("a projection", &app.save_bytes(Form::Projection).unwrap());
}

#[test]
fn one_that_ends_in_the_middle_or_is_no_document_says_the_same() {
    let doc = Document::default();
    let whole = grind_sheet::write_bytes(&doc, Form::Flat).unwrap();
    let app = grind_sheet::App::new();
    app.open_document(in_turns(&whole[..whole.len() - 40]).0.unwrap())
        .unwrap();
    assert!(app.is_cut_short());
    let refused = |read: grind_sheet::Result<Document>| read.err().map(|error| error.to_string());
    let no_xml = b"<a><b></a>";
    assert_eq!(
        refused(in_turns(no_xml).0),
        refused(grind_sheet::read_bytes("", no_xml))
    );
    assert!(in_turns(b"PK\x03\x04 and no more").0.is_err());
}
