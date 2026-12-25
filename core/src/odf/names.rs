// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Namespace URIs and name resolution. **\[GENERIC\]**
//!
//! Dispatch keys on `(namespace-uri, local-name)`, never the prefix (`doc/ods-format.md` §8.1):
//! prefixes vary and can be redeclared on any element. An unrecognised URI resolves to
//! [`Ns::Other`], which every lookup misses, routing the element to `Ignore`.

/// A namespace we recognise. Everything else is [`Ns::Other`] — a value, not a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ns {
    Office,
    Table,
    Text,
    /// `number:` — the data-style namespace, whose URI says `datastyle` rather than
    /// `number` (the prefix is conventional, the URI is normative — §8.1).
    Number,
    /// `style:` — style elements and their properties (§5.1).
    Style,
    /// `fo:` — the XSL-FO-compatible properties a style is mostly made of: fonts, colours,
    /// borders, alignment.
    Fo,
    /// `svg:` — ODF's SVG-compatible namespace. Carries `svg:font-family`, which is where a
    /// `style:font-face` says which family it actually stands for.
    Svg,
    /// `xlink:` — W3C XLink, not an ODF namespace at all. Carries `xlink:href`, which is how
    /// every document type spells "points at something": a hyperlink's target, an image's
    /// file, an embedded object's path.
    Xlink,
    /// LibreOffice's calc extension namespace. Recognised because it carries a legitimate
    /// alias for `office:value-type` (§9).
    Calcext,
    /// LibreOffice's office-wide extension namespace. Recognised because a list level's
    /// `loext:num-list-format` is the label Writer actually shows, where ODF's own attributes
    /// cannot spell it (`doc/odt-format.md` §5c fact 21).
    Loext,
    /// `draw:` — `draw:frame`, `draw:image`, and the rest of a drawing shape.
    Draw,
    /// `chart:` — `chart:chart`, `chart:series`, `chart:axis` and the rest of a chart's own
    /// embedded document (`grind_sheet::chart`, `doc/chart-format.md`).
    Chart,
    /// `form:` — a form's controls (`office:forms`). The spreadsheet reads one of them, the
    /// checkbox (`doc/ods-format.md` §3.5).
    Form,
    /// `xml:` — the namespace the `xml` prefix is bound to by XML itself, which carries
    /// `xml:id`, the identifier a `draw:control` points at.
    Xml,
    /// `config:` — the application settings in `settings.xml` (`office:settings`), some of which
    /// change how a document lays out.
    Config,
    /// `dc:` — Dublin Core, who wrote something and when.
    Dc,
    Other,
}

pub const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
pub const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
pub const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
pub const NUMBER: &str = "urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0";
pub const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
pub const FO: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
pub const SVG: &str = "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0";
/// OpenFormula: the `of:` that opens a `table:formula` value.
pub const OF: &str = "urn:oasis:names:tc:opendocument:xmlns:of:1.2";
/// W3C, not OASIS — the one namespace here that ODF borrows rather than defines.
pub const XLINK: &str = "http://www.w3.org/1999/xlink";
pub const CALCEXT: &str = "urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0";
pub const LOEXT: &str = "urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0";
pub const DRAW: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
pub const CHART: &str = "urn:oasis:names:tc:opendocument:xmlns:chart:1.0";
pub const FORM: &str = "urn:oasis:names:tc:opendocument:xmlns:form:1.0";
/// Bound to the `xml` prefix by the XML specification itself, never declared in a document.
pub const XML: &str = "http://www.w3.org/XML/1998/namespace";
pub const CONFIG: &str = "urn:oasis:names:tc:opendocument:xmlns:config:1.0";
/// Dublin Core's own, which ODF borrows.
pub const DC: &str = "http://purl.org/dc/elements/1.1/";

impl Ns {
    /// The prefix ODF's own schema spells the namespace with, whatever a document binds; `?` for
    /// one this crate does not know.
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Ns::Office => "office",
            Ns::Table => "table",
            Ns::Text => "text",
            Ns::Number => "number",
            Ns::Style => "style",
            Ns::Fo => "fo",
            Ns::Svg => "svg",
            Ns::Xlink => "xlink",
            Ns::Calcext => "calcext",
            Ns::Loext => "loext",
            Ns::Draw => "draw",
            Ns::Chart => "chart",
            Ns::Form => "form",
            Ns::Xml => "xml",
            Ns::Config => "config",
            Ns::Dc => "dc",
            Ns::Other => "?",
        }
    }

    #[must_use]
    pub fn from_uri(uri: &str) -> Ns {
        match uri {
            OFFICE => Ns::Office,
            TABLE => Ns::Table,
            TEXT => Ns::Text,
            NUMBER => Ns::Number,
            STYLE => Ns::Style,
            FO => Ns::Fo,
            SVG => Ns::Svg,
            XLINK => Ns::Xlink,
            CALCEXT => Ns::Calcext,
            LOEXT => Ns::Loext,
            DRAW => Ns::Draw,
            CHART => Ns::Chart,
            FORM => Ns::Form,
            XML => Ns::Xml,
            CONFIG => Ns::Config,
            DC => Ns::Dc,
            _ => Ns::Other,
        }
    }
}

/// A resolved element or attribute name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub ns: Ns,
    pub local: String,
}

impl Name {
    pub fn new(ns: Ns, local: impl Into<String>) -> Self {
        Self {
            ns,
            local: local.into(),
        }
    }

    #[must_use]
    pub fn is(&self, ns: Ns, local: &str) -> bool {
        self.ns == ns && self.local == local
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_namespace_is_known_by_its_uri_and_nothing_else() {
        for (uri, ns) in [
            (OFFICE, Ns::Office),
            (TABLE, Ns::Table),
            (TEXT, Ns::Text),
            (NUMBER, Ns::Number),
            (STYLE, Ns::Style),
            (FO, Ns::Fo),
            (SVG, Ns::Svg),
            (XLINK, Ns::Xlink),
            (CALCEXT, Ns::Calcext),
            (LOEXT, Ns::Loext),
            (DRAW, Ns::Draw),
            (CHART, Ns::Chart),
            (FORM, Ns::Form),
            (XML, Ns::Xml),
            (CONFIG, Ns::Config),
            (DC, Ns::Dc),
            (OF, Ns::Other),
            ("table", Ns::Other),
        ] {
            assert_eq!(Ns::from_uri(uri), ns, "{uri}");
        }
    }

    #[test]
    fn a_name_is_its_namespace_and_local_name_together() {
        let name = Name::new(Ns::Table, "table-cell");
        assert!(name.is(Ns::Table, "table-cell"));
        assert!(!name.is(Ns::Text, "table-cell"));
        assert!(!name.is(Ns::Table, "table-row"));
        assert!(!name.is(Ns::Text, "p"));
    }
}
