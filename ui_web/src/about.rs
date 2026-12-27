// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The About dialog: the build, and every third-party component with its licence
//! (`grind_core::third_party`). A native `<dialog>`, which the browser gives Esc, focus and a
//! backdrop; each component is a `<details>`, one line until opened.

use grind_core::third_party;
use grind_core::tr;
use std::fmt::Write as _;

/// The dialog's content.
#[must_use]
pub fn html() -> String {
    let mut out = String::new();
    out.push_str("<h2>Grind</h2>");
    let _ = write!(
        out,
        "<pre class=\"about-build\">{}</pre>",
        escape(&grind_core::build_info::describe(
            "grind-web",
            env!("CARGO_PKG_VERSION")
        ))
    );
    let _ = write!(
        out,
        "<p>{} <a href=\"https://github.com/fwilhe2/grind\" target=\"_blank\" \
         rel=\"noopener\">{}</a></p>",
        tr!("Free software under the GNU Affero General Public License, version 3 or later."),
        tr!("Source")
    );
    let _ = write!(
        out,
        "<h3>{}</h3><div class=\"about-list\">",
        tr!(
            "Third-party components ({n})",
            n = third_party::components().len()
        )
    );
    for component in third_party::components() {
        let _ = write!(
            out,
            "<details><summary>{} <span class=\"about-licence\">{}</span></summary>",
            escape(&component.title()),
            escape(component.licence)
        );
        if !component.copyright.is_empty() {
            let _ = write!(out, "<p>{}</p>", escape(component.copyright));
        }
        let _ = write!(out, "<pre>{}</pre></details>", escape(&component.text()));
    }
    out.push_str("</div>");
    out.push_str(&closing());
    out
}

/// The button that closes a dialog which is only read.
pub(crate) fn closing() -> String {
    format!(
        "<form method=\"dialog\"><button class=\"about-close\" type=\"submit\">{}</button></form>",
        tr!("Close")
    )
}

/// The two buttons of a dialog that asks: Cancel, and `agree` answering `value`.
pub(crate) fn asking(agree: &str, value: &str) -> String {
    format!(
        "<div class=\"alt-actions\">\
         <button type=\"submit\" value=\"cancel\">{}</button>\
         <button class=\"alt-save\" type=\"submit\" value=\"{value}\">{agree}</button></div>",
        tr!("Cancel")
    )
}

pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_component_is_a_row_and_its_text_is_escaped() {
        let html = html();
        assert_eq!(
            html.matches("<details>").count(),
            third_party::components().len()
        );
        assert!(html.contains("Liberation Fonts 2.1.5"));
        assert!(html.contains("grind-web v"), "the build");
        // An author's address is text here, not a tag.
        assert!(!html.contains("<dtolnay@gmail.com>"));
        assert!(html.contains("&lt;dtolnay@gmail.com&gt;"));
    }
}
