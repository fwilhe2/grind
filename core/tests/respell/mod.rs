// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A document with its attributes spelled another legal way, for the tests that a writer finds them
//! all the same. The document crates' tests reach this with `#[path]`.

use grind_core::odf::xml;

/// `document` with `equals` between the name and the value of every attribute.
pub fn respelled(document: &str, equals: &str) -> String {
    let mut out = String::with_capacity(document.len() * 5 / 4);
    let mut rest = document;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        // A declaration, a comment or a part in CDATA has no attributes, whatever it looks like.
        let close = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")]
            .into_iter()
            .find(|(open, _)| rest.starts_with(open))
            .and_then(|(_, close)| rest.find(close).map(|at| at + close.len()));
        if let Some(end) = close {
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        let end = xml::tag_end(rest.as_bytes(), 0).expect("a tag that ends");
        let mut at = 0;
        for attribute in xml::attributes(&rest[..end]) {
            let range = attribute.range;
            out.push_str(&rest[at..range.start]);
            out.push_str(attribute.name);
            out.push_str(equals);
            out.push_str(&rest[range.end - attribute.value.len() - 2..range.end]);
            at = range.end;
        }
        out.push_str(&rest[at..end]);
        rest = &rest[end..];
    }
    out + rest
}
