// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A document's metadata (`office:meta`, rng:7954), read and set on the bytes of a whole ODF
//! file, flat or package; and the anonymous scrub, which takes out every name, time and machine
//! setting the file carries (`doc/metadata.md`). Everything else stays the file's own bytes.
//! **\[GENERIC\]**

use crate::{said, tr_later};
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};
use std::ops::Range;

use quick_xml::NsReader;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;

use super::names::{CONFIG, DC, LOEXT, OFFICE};
use super::{envelope, package, xml};
use crate::Moment;
use crate::{Error, Result};

const META: &str = "urn:oasis:names:tc:opendocument:xmlns:meta:1.0";
const MANIFEST: &str = "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0";

/// What `office:meta` says, as written.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Meta {
    pub title: Option<String>,
    pub subject: Option<String>,
    pub description: Option<String>,
    pub keywords: Vec<String>,
    pub language: Option<String>,
    /// `meta:initial-creator`: who made it.
    pub initial_creator: Option<String>,
    /// `dc:creator`: who saved it last.
    pub creator: Option<String>,
    pub created: Option<String>,
    pub modified: Option<String>,
    pub generator: Option<String>,
}

impl Meta {
    /// The metadata of an ODF file, flat or package; empty when it has none.
    ///
    /// # Errors
    /// When the file is not readable as ODF, or is password-protected.
    pub fn read(file: &[u8]) -> Result<Meta> {
        read(file)
    }

    /// Every field the document states, labelled, in the order every window and `grind meta`
    /// list them; a field it does not state is left out.
    #[must_use]
    pub fn rows(&self) -> Vec<(&'static str, String)> {
        [
            (tr_later!("Title"), self.title.clone()),
            (tr_later!("Subject"), self.subject.clone()),
            (tr_later!("Description"), self.description.clone()),
            (
                tr_later!("Keywords"),
                (!self.keywords.is_empty()).then(|| self.keywords.join(", ")),
            ),
            (tr_later!("Language"), self.language.clone()),
            (tr_later!("Author"), self.initial_creator.clone()),
            (tr_later!("Saved by"), self.creator.clone()),
            (tr_later!("Created"), self.created.clone()),
            (tr_later!("Modified"), self.modified.clone()),
            (tr_later!("Generator"), self.generator.clone()),
        ]
        .into_iter()
        .filter_map(|(label, value)| Some((label, value?)))
        .collect()
    }

    /// [`Meta::rows`] a line each, `Label: value`, for a window that shows plain text — or
    /// [`Meta::NONE`] when there are none.
    #[must_use]
    pub fn text(&self) -> String {
        let rows = self.rows();
        if rows.is_empty() {
            return said(Self::NONE).to_owned();
        }
        let mut text = String::new();
        for (label, value) in rows {
            let _ = writeln!(text, "{}: {value}", said(label));
        }
        text
    }

    /// What a window says for a document that states no metadata.
    pub const NONE: &'static str =
        tr_later!("This document states no title, author or other properties.");

    /// [`Meta::rows`] but the [`Meta::editable`] ones: what a window shows and does not edit.
    #[must_use]
    pub fn read_only_rows(&self) -> Vec<(&'static str, String)> {
        let editable = self.editable().map(|(label, _)| label);
        self.rows()
            .into_iter()
            .filter(|(label, _)| !editable.contains(label))
            .collect()
    }

    /// The fields a window edits, labelled as [`Meta::rows`] labels them; keywords comma-separated.
    #[must_use]
    pub fn editable(&self) -> [(&'static str, String); 5] {
        let field = |value: &Option<String>| value.clone().unwrap_or_default();
        [
            (tr_later!("Title"), field(&self.title)),
            (tr_later!("Subject"), field(&self.subject)),
            (tr_later!("Description"), field(&self.description)),
            (tr_later!("Keywords"), self.keywords.join(", ")),
            (
                tr_later!("Author"),
                self.author().unwrap_or_default().to_owned(),
            ),
        ]
    }

    /// Who wrote it: the person who made it, else the one who saved it last.
    #[must_use]
    pub fn author(&self) -> Option<&str> {
        self.initial_creator.as_deref().or(self.creator.as_deref())
    }
}

/// Fields to set. `None` leaves a field as it is; an empty string or list removes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MetaChanges {
    pub title: Option<String>,
    pub subject: Option<String>,
    pub description: Option<String>,
    pub keywords: Option<Vec<String>>,
    /// Written as both who made it and who saved it last, so the two cannot disagree.
    pub author: Option<String>,
}

impl MetaChanges {
    /// The file with these changes made to its metadata. A package without `meta.xml` gains one.
    ///
    /// # Errors
    /// When the file is not readable as ODF, or is password-protected.
    pub fn apply(&self, file: &[u8]) -> Result<Vec<u8>> {
        set(file, self)
    }

    /// What a window's [`Meta::editable`] fields, as edited, change in `meta`: only the fields
    /// that differ, so a dialog closed without an edit changes nothing.
    #[must_use]
    pub fn edited(meta: &Meta, fields: [String; 5]) -> MetaChanges {
        let [title, subject, description, keywords, author] = fields.map(|f| f.trim().to_owned());
        let changed =
            |was: Option<&str>, now: String| (was.unwrap_or_default() != now).then_some(now);
        let keywords: Vec<String> = keywords
            .split(',')
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_owned)
            .collect();
        MetaChanges {
            title: changed(meta.title.as_deref(), title),
            subject: changed(meta.subject.as_deref(), subject),
            description: changed(meta.description.as_deref(), description),
            keywords: (keywords != meta.keywords).then_some(keywords),
            author: changed(meta.author(), author),
        }
    }

    /// One [`Meta::editable`] field, named by its label in any case, set to `value` (empty
    /// removes it); `None` for a name that is not one of them.
    #[must_use]
    pub fn one(meta: &Meta, field: &str, value: &str) -> Option<MetaChanges> {
        let editable = meta.editable();
        let at = editable
            .iter()
            .position(|(label, _)| label.eq_ignore_ascii_case(field))?;
        let mut fields = editable.map(|(_, value)| value);
        value.clone_into(&mut fields[at]);
        Some(MetaChanges::edited(meta, fields))
    }

    /// Whether these change nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == MetaChanges::default()
    }

    /// These, then `later`: a field `later` sets is its, the rest are these.
    #[must_use]
    pub fn then(&self, later: &MetaChanges) -> MetaChanges {
        MetaChanges {
            title: later.title.clone().or_else(|| self.title.clone()),
            subject: later.subject.clone().or_else(|| self.subject.clone()),
            description: later
                .description
                .clone()
                .or_else(|| self.description.clone()),
            keywords: later.keywords.clone().or_else(|| self.keywords.clone()),
            author: later.author.clone().or_else(|| self.author.clone()),
        }
    }

    /// `meta` as it reads once these are applied to its file.
    #[must_use]
    pub fn onto(&self, mut meta: Meta) -> Meta {
        let set = |field: &mut Option<String>, value: &Option<String>| {
            if let Some(value) = value {
                *field = (!value.is_empty()).then(|| value.clone());
            }
        };
        set(&mut meta.title, &self.title);
        set(&mut meta.subject, &self.subject);
        set(&mut meta.description, &self.description);
        if let Some(keywords) = &self.keywords {
            meta.keywords.clone_from(keywords);
        }
        set(&mut meta.initial_creator, &self.author);
        set(&mut meta.creator, &self.author);
        meta
    }

    fn touches(&self, uri: &str, local: &str) -> bool {
        match (uri, local) {
            (DC, "title") => self.title.is_some(),
            (DC, "subject") => self.subject.is_some(),
            (DC, "description") => self.description.is_some(),
            (META, "keyword") => self.keywords.is_some(),
            (META, "initial-creator") | (DC, "creator") => self.author.is_some(),
            _ => false,
        }
    }

    fn elements(&self, dc: &str, meta: &str) -> String {
        let mut out = String::new();
        let mut put = |prefix: &str, local: &str, value: &str| {
            if !value.is_empty() {
                let _ = write!(
                    out,
                    "<{prefix}:{local}>{}</{prefix}:{local}>",
                    xml::esc(value)
                );
            }
        };
        put(dc, "title", self.title.as_deref().unwrap_or_default());
        put(dc, "subject", self.subject.as_deref().unwrap_or_default());
        put(
            dc,
            "description",
            self.description.as_deref().unwrap_or_default(),
        );
        for keyword in self.keywords.iter().flatten() {
            put(meta, "keyword", keyword);
        }
        let author = self.author.as_deref().unwrap_or_default();
        put(meta, "initial-creator", author);
        put(dc, "creator", author);
        out
    }
}

/// The metadata of an ODF file, flat or package; empty when it has none.
///
/// # Errors
/// When the file is not readable as ODF, or is password-protected.
pub(crate) fn read(file: &[u8]) -> Result<Meta> {
    let part = if package::is_package(file) {
        package::content_xml(file)?;
        match package::part(file, "meta.xml") {
            Some(part) => part,
            None => return Ok(Meta::default()),
        }
    } else {
        file.to_vec()
    };
    let mut meta = Meta::default();
    each_meta_field(&part, &mut |uri, local, text| {
        let text = text.trim().to_owned();
        let slot = match (uri, local) {
            (DC, "title") => &mut meta.title,
            (DC, "subject") => &mut meta.subject,
            (DC, "description") => &mut meta.description,
            (DC, "language") => &mut meta.language,
            (DC, "creator") => &mut meta.creator,
            (DC, "date") => &mut meta.modified,
            (META, "initial-creator") => &mut meta.initial_creator,
            (META, "creation-date") => &mut meta.created,
            (META, "generator") => &mut meta.generator,
            (META, "keyword") => {
                if !text.is_empty() {
                    meta.keywords.push(text);
                }
                return;
            }
            _ => return,
        };
        if !text.is_empty() {
            *slot = Some(text);
        }
    })?;
    Ok(meta)
}

/// The file with `changes` made to its metadata. A package without `meta.xml` gains one.
///
/// # Errors
/// When the file is not readable as ODF, or is password-protected.
pub(crate) fn set(file: &[u8], changes: &MetaChanges) -> Result<Vec<u8>> {
    if !package::is_package(file) {
        return set_in(file, changes);
    }
    let content = package::content_xml(file)?;
    if let Some(part) = package::part(file, "meta.xml") {
        return rezip(file, &[("meta.xml", set_in(&part, changes)?)], &[], None);
    }
    let elements = changes.elements("dc", "meta");
    if elements.is_empty() {
        return Ok(file.to_vec());
    }
    let version = root_attribute(&content, OFFICE, "version").unwrap_or_else(|| "1.4".into());
    let part = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta xmlns:office=\"{OFFICE}\" \
         xmlns:dc=\"{DC}\" xmlns:meta=\"{META}\" office:version=\"{}\"><office:meta>{elements}\
         </office:meta></office:document-meta>",
        xml::esc(&version)
    );
    rezip(
        file,
        &[("meta.xml", part.into_bytes())],
        &["meta.xml"],
        None,
    )
}

/// The file with every name, time and machine setting it carries taken out: who made, saved
/// and printed it and when, how long it was edited, what wrote it, the template's path, its
/// user-defined fields, the printer and database it was last used with, comments' authors and
/// dates, tracked changes' authors (the empty name) and dates (`moment`), signatures, and each
/// package entry's time (`moment` too).
///
/// # Errors
/// When the file is not readable as ODF, or is password-protected.
pub fn scrub(file: &[u8], moment: &Moment) -> Result<Vec<u8>> {
    let date = moment.iso();
    if !package::is_package(file) {
        return rewrite(file, &|seen| scrubbed(seen, &date));
    }
    package::content_xml(file)?;
    let mut replace = Vec::new();
    for name in [
        "content.xml",
        "styles.xml",
        "meta.xml",
        "settings.xml",
        "META-INF/manifest.xml",
    ] {
        if let Some(part) = package::part(file, name) {
            replace.push((name, rewrite(&part, &|seen| scrubbed(seen, &date))?));
        }
    }
    let touch = zip::DateTime::from_date_and_time(
        moment.year,
        moment.month,
        moment.day,
        moment.hour,
        moment.minute,
        moment.second,
    )
    .unwrap_or_default();
    rezip(file, &replace, &[], Some(touch))
}

fn scrubbed(seen: &Seen<'_>, date: &str) -> Edit {
    let parent = seen
        .ancestors
        .last()
        .map(|(uri, local)| (uri.as_str(), local.as_str()));
    match (parent, seen.uri, seen.local) {
        (
            Some((OFFICE, "meta")),
            META,
            "initial-creator" | "printed-by" | "creation-date" | "print-date" | "editing-cycles"
            | "editing-duration" | "generator" | "template" | "user-defined" | "auto-reload",
        )
        | (Some((OFFICE, "meta" | "annotation")), DC, "creator" | "date")
        | (Some((OFFICE, "annotation")), META, "creator-initials" | "date-string")
        | (Some((OFFICE, "annotation")), LOEXT, "sender-initials") => Edit::Drop,
        // The schema wants both in a tracked change (rng:7732).
        (Some((OFFICE, "change-info")), DC, "creator") => Edit::Text(String::new()),
        (Some((OFFICE, "change-info")), DC, "date") => Edit::Text(date.to_owned()),
        (_, CONFIG, "config-item")
            if seen.attribute(CONFIG, "name").is_some_and(|name| {
                name.starts_with("Printer")
                    || name.starts_with("CurrentDatabase")
                    || name == "PrintFaxName"
            }) =>
        {
            Edit::Drop
        }
        (_, MANIFEST, "file-entry")
            if seen.attribute(MANIFEST, "full-path").is_some_and(|path| {
                path.starts_with("META-INF/") && path.contains("signatures")
            }) =>
        {
            Edit::Drop
        }
        _ => Edit::Keep,
    }
}

/// `xml` with the fields `changes` names replaced, inside `office:meta`, which is made when the
/// document has none.
fn set_in(xml: &[u8], changes: &MetaChanges) -> Result<Vec<u8>> {
    let kept = rewrite(xml, &|seen| {
        let in_meta = seen
            .ancestors
            .last()
            .is_some_and(|(uri, local)| uri == OFFICE && local == "meta");
        if in_meta && changes.touches(seen.uri, seen.local) {
            Edit::Drop
        } else {
            Edit::Keep
        }
    })?;
    let mut declare = Vec::new();
    let mut prefix = |uri: &str, wanted: &str| {
        envelope::prefix_for(&kept, uri).unwrap_or_else(|| {
            declare.push((format!("xmlns:{wanted}"), uri.to_owned()));
            wanted.to_owned()
        })
    };
    let elements = changes.elements(&prefix(DC, "dc"), &prefix(META, "meta"));
    let office = envelope::prefix_for(&kept, OFFICE).unwrap_or_else(|| "office".into());
    if elements.is_empty() {
        return Ok(kept);
    }
    let found = office_meta(&kept).ok_or_else(|| Error::Xml("no root element".into()))?;
    let mut out = kept.clone();
    match found.meta {
        Some((_, Some(end_tag))) => {
            out.splice(end_tag..end_tag, elements.into_bytes());
        }
        Some((start, None)) => {
            let tag = String::from_utf8_lossy(&kept[start.clone()]).into_owned();
            let name = String::from_utf8_lossy(envelope::qname(tag.as_bytes())).into_owned();
            let open = format!(
                "{}>",
                tag.trim_end_matches('>').trim_end_matches('/').trim_end()
            );
            out.splice(start, format!("{open}{elements}</{name}>").into_bytes());
        }
        None => {
            let at = found.root.end;
            out.splice(
                at..at,
                format!("<{office}:meta>{elements}</{office}:meta>").into_bytes(),
            );
        }
    }
    if !declare.is_empty() {
        let root = String::from_utf8_lossy(&out[found.root.clone()]).into_owned();
        let changes: Vec<(&str, Option<&str>)> = declare
            .iter()
            .map(|(name, uri)| (name.as_str(), Some(uri.as_str())))
            .collect();
        out.splice(
            found.root,
            envelope::set_attributes(&root, &changes).into_bytes(),
        );
    }
    Ok(out)
}

struct Found {
    root: Range<usize>,
    /// `office:meta`'s start tag, and where its end tag starts unless it is self-closed.
    meta: Option<(Range<usize>, Option<usize>)>,
}

/// Where the root's start tag is, and `office:meta` among its children (or under
/// `office:document-meta`'s, in `meta.xml`).
fn office_meta(bytes: &[u8]) -> Option<Found> {
    let mut found: Option<Found> = None;
    let mut open_meta: Option<Range<usize>> = None;
    walk(bytes, &mut |step| {
        match step {
            Step::Open { depth: 0, span, .. } => {
                found = Some(Found {
                    root: span,
                    meta: None,
                });
            }
            Step::Open {
                depth: 1,
                uri: OFFICE,
                local: "meta",
                span,
                empty,
            } => {
                if let Some(found) = found.as_mut() {
                    if empty {
                        found.meta = Some((span, None));
                    } else {
                        open_meta = Some(span);
                    }
                }
            }
            Step::Close { depth: 1, span } => {
                if let (Some(found), Some(start)) = (found.as_mut(), open_meta.take()) {
                    found.meta = Some((start, Some(span.start)));
                }
            }
            _ => {}
        }
        true
    })
    .ok()?;
    found
}

fn root_attribute(bytes: &[u8], uri: &str, local: &str) -> Option<String> {
    let mut value = None;
    walk(bytes, &mut |step| {
        if let Step::Attributes {
            depth: 0,
            attributes,
        } = step
        {
            value = attributes
                .iter()
                .find(|(u, l, _)| u == uri && l == local)
                .map(|(_, _, v)| v.clone());
            return false;
        }
        true
    })
    .ok()?;
    value
}

/// Each direct child of `office:meta`: its namespace, local name and text.
fn each_meta_field(bytes: &[u8], visit: &mut dyn FnMut(&str, &str, &str)) -> Result<()> {
    let mut field: Option<(String, String, String)> = None;
    let mut meta_depth = None;
    walk(bytes, &mut |step| {
        match step {
            Step::Open {
                depth,
                uri,
                local,
                empty,
                ..
            } => {
                if meta_depth.is_none() && uri == OFFICE && local == "meta" && !empty {
                    meta_depth = Some(depth);
                } else if meta_depth.is_some_and(|m| depth == m + 1) {
                    if empty {
                        visit(uri, local, "");
                    } else {
                        field = Some((uri.to_owned(), local.to_owned(), String::new()));
                    }
                }
            }
            Step::Text(text) => {
                if let Some((_, _, buf)) = field.as_mut() {
                    buf.push_str(text);
                }
            }
            Step::Close { depth, .. } => {
                if meta_depth.is_some_and(|m| depth == m + 1) {
                    if let Some((uri, local, text)) = field.take() {
                        visit(&uri, &local, &text);
                    }
                } else if meta_depth == Some(depth) {
                    return false;
                }
            }
            Step::Attributes { .. } => {}
        }
        true
    })
}

/// One element as a [`rewrite`] rule sees it.
struct Seen<'a> {
    /// Namespace URI and local name of each open element, the root first.
    ancestors: &'a [(String, String)],
    uri: &'a str,
    local: &'a str,
    attributes: &'a [(String, String, String)],
}

impl Seen<'_> {
    fn attribute(&self, uri: &str, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(u, l, _)| u == uri && l == local)
            .map(|(_, _, v)| v.as_str())
    }
}

enum Edit {
    Keep,
    /// The element, start tag through end tag.
    Drop,
    /// The element kept, its content replaced by this text.
    Text(String),
}

/// `bytes` with each element `rule` does not keep dropped or given new text; every other byte as
/// it was. Elements inside one dropped or rewritten are not shown to `rule`.
fn rewrite(bytes: &[u8], rule: &dyn Fn(&Seen<'_>) -> Edit) -> Result<Vec<u8>> {
    let mut stack: Vec<(String, String)> = Vec::new();
    let mut cuts: Vec<(Range<usize>, String)> = Vec::new();
    // While inside an element being dropped or rewritten: its depth, where the cut starts, and
    // the text going in (`None` to drop).
    let mut active: Option<(usize, usize, Option<String>)> = None;
    let mut opened: Option<(String, String, Range<usize>, bool)> = None;
    walk(bytes, &mut |step| {
        match step {
            Step::Open {
                uri,
                local,
                span,
                empty,
                ..
            } => {
                opened = Some((uri.to_owned(), local.to_owned(), span, empty));
            }
            Step::Attributes { depth, attributes } => {
                let (uri, local, span, empty) = opened.take().unwrap_or_default();
                if active.is_none() {
                    let seen = Seen {
                        ancestors: &stack,
                        uri: &uri,
                        local: &local,
                        attributes: &attributes,
                    };
                    match (rule(&seen), empty) {
                        (Edit::Keep, _) => {}
                        (Edit::Drop, true) => cuts.push((span, String::new())),
                        (Edit::Drop, false) => active = Some((depth, span.start, None)),
                        (Edit::Text(text), true) => {
                            let tag = String::from_utf8_lossy(&bytes[span.clone()]).into_owned();
                            let name = String::from_utf8_lossy(envelope::qname(tag.as_bytes()));
                            let open = tag.trim_end_matches('>').trim_end_matches('/').trim_end();
                            cuts.push((span, format!("{open}>{}</{name}>", xml::esc(&text))));
                        }
                        (Edit::Text(text), false) => active = Some((depth, span.end, Some(text))),
                    }
                }
                if !empty {
                    stack.push((uri, local));
                }
            }
            // A self-closed element's close: it was never pushed.
            Step::Close { span, .. } if span.is_empty() => {}
            Step::Close { depth, span } => {
                stack.pop();
                if let Some((_, start, text)) = active.take_if(|(at, ..)| *at == depth) {
                    match text {
                        None => cuts.push((start..span.end, String::new())),
                        Some(text) => cuts.push((start..span.start, xml::esc(&text))),
                    }
                }
            }
            Step::Text(_) => {}
        }
        true
    })?;
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    cuts.sort_by_key(|(range, _)| range.start);
    for (range, with) in cuts {
        if range.start < at {
            continue;
        }
        out.extend_from_slice(&bytes[at..range.start]);
        out.extend_from_slice(with.as_bytes());
        at = range.end;
    }
    out.extend_from_slice(&bytes[at..]);
    Ok(out)
}

enum Step<'a> {
    /// A start tag; `Attributes` follows it at once.
    Open {
        depth: usize,
        uri: &'a str,
        local: &'a str,
        span: Range<usize>,
        empty: bool,
    },
    /// The attributes of the element just opened, each as namespace URI, local name and value.
    Attributes {
        depth: usize,
        attributes: Vec<(String, String, String)>,
    },
    Text(&'a str),
    /// An end tag, or the end of a self-closed element (whose span is then empty).
    Close {
        depth: usize,
        span: Range<usize>,
    },
}

/// Every element and piece of text of `bytes` in order, until `visit` returns `false`.
fn walk(bytes: &[u8], visit: &mut dyn FnMut(Step<'_>) -> bool) -> Result<()> {
    let mut reader = NsReader::from_reader(bytes);
    reader.config_mut().trim_text(false);
    let shift = xml::bom_len(bytes);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let uri_of = |rr: ResolveResult<'_>| match rr {
        ResolveResult::Bound(n) => n.as_ref().to_owned(),
        _ => String::new(),
    };
    loop {
        let from = reader.buffer_position() as usize + shift;
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| Error::Xml(e.to_string()))?;
        let span = from..reader.buffer_position() as usize + shift;
        let go = match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                let (rr, local) = reader.resolver().resolve_element(e.name());
                let uri = uri_of(rr);
                let local = local.as_ref().to_owned();
                let attributes = attributes(&reader, e);
                let go = visit(Step::Open {
                    depth,
                    uri: &uri,
                    local: &local,
                    span: span.clone(),
                    empty,
                }) && visit(Step::Attributes { depth, attributes });
                if empty {
                    go && visit(Step::Close {
                        depth,
                        span: span.end..span.end,
                    })
                } else {
                    depth += 1;
                    go
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                visit(Step::Close { depth, span })
            }
            Event::Text(t) => visit(Step::Text(&t.xml10_content())),
            Event::GeneralRef(r) => {
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c.to_string()),
                    Ok(None) => quick_xml::escape::resolve_predefined_entity(&r).map(str::to_owned),
                    Err(_) => None,
                };
                resolved.is_none_or(|text| visit(Step::Text(&text)))
            }
            Event::CData(t) => visit(Step::Text(&t.into_inner())),
            Event::Eof => break,
            _ => true,
        };
        if !go {
            break;
        }
        buf.clear();
    }
    Ok(())
}

fn attributes(reader: &NsReader<&[u8]>, e: &BytesStart<'_>) -> Vec<(String, String, String)> {
    e.attributes()
        .flatten()
        .map(|attr| {
            let (rr, local) = reader.resolver().resolve_attribute(attr.key);
            let uri = match rr {
                ResolveResult::Bound(n) => n.as_ref().to_owned(),
                _ => String::new(),
            };
            let value = attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_or_else(|_| attr.value.to_string(), std::borrow::Cow::into_owned);
            (uri, local.as_ref().to_owned(), value)
        })
        .collect()
}

/// The package again, with `replace`'s parts in place of (or added to) its own and, when `touch`
/// is given, every entry dated then. A part named in `declare` gets a manifest entry. Every other
/// entry is copied raw, compression and all.
fn rezip(
    original: &[u8],
    replace: &[(&str, Vec<u8>)],
    declare: &[&str],
    touch: Option<zip::DateTime>,
) -> Result<Vec<u8>> {
    let zip = |e: zip::result::ZipError| Error::Package(e.to_string());
    let mut archive = package::archive(original)?;
    let mut names: Vec<String> = (0..archive.len())
        .filter_map(|i| {
            let entry = archive.by_index_raw(i).ok()?;
            Some(String::from_utf8_lossy(entry.name_raw()).into_owned())
        })
        .collect();
    // `mimetype` first, as §3.3 wants; the rest in the package's own order.
    names.sort_by_key(|name| name != "mimetype");
    let mut manifest = None;
    if !declare.is_empty() {
        let part = package::part(original, "META-INF/manifest.xml")
            .ok_or_else(|| Error::Package("no META-INF/manifest.xml".into()))?;
        manifest = Some(declared(&part, declare));
    }
    let options = |name: &str| {
        let method = if name == "mimetype" {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        let options = zip::write::SimpleFileOptions::default().compression_method(method);
        match touch {
            Some(time) => options.last_modified_time(time),
            None => options,
        }
    };
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let signature = |name: &str| {
        touch.is_some() && name.starts_with("META-INF/") && name.contains("signatures")
    };
    for name in &names {
        if signature(name) {
            continue;
        }
        let new = replace
            .iter()
            .find(|(path, _)| path == name)
            .map(|(_, bytes)| bytes.as_slice())
            .or_else(|| {
                (name == "META-INF/manifest.xml")
                    .then_some(manifest.as_deref())
                    .flatten()
            });
        if let Some(bytes) = new {
            w.start_file(name.as_str(), options(name)).map_err(zip)?;
            w.write_all(bytes)?;
            continue;
        }
        let Some(i) = archive.index_for_name(name) else {
            continue;
        };
        let entry = archive.by_index_raw(i).map_err(zip)?;
        match touch {
            Some(time) => w.raw_copy_file_touch(entry, time, None).map_err(zip)?,
            None => w.raw_copy_file(entry).map_err(zip)?,
        }
    }
    for (path, bytes) in replace {
        if !names.iter().any(|n| n == path) {
            w.start_file(*path, options(path)).map_err(zip)?;
            w.write_all(bytes)?;
        }
    }
    Ok(w.finish().map_err(zip)?.into_inner())
}

/// The manifest with an entry for each of `paths`, before its end tag.
fn declared(manifest: &[u8], paths: &[&str]) -> Vec<u8> {
    let prefix = envelope::prefix_for(manifest, MANIFEST).unwrap_or_else(|| "manifest".into());
    let mut entries = String::new();
    for path in paths {
        let _ = write!(
            entries,
            "<{prefix}:file-entry {prefix}:full-path=\"{}\" {prefix}:media-type=\"text/xml\"/>",
            xml::esc(path)
        );
    }
    let at = manifest
        .iter()
        .rposition(|&c| c == b'<')
        .unwrap_or(manifest.len());
    let mut out = manifest.to_vec();
    out.splice(at..at, entries.into_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in parts {
            w.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn a_mimetype_out_of_place_is_put_first_and_the_rest_keep_their_order() {
        let original = package(&[
            ("content.xml", "<c/>"),
            ("mimetype", "m"),
            ("a.xml", "<a/>"),
        ]);
        let out = rezip(&original, &[("a.xml", b"<b/>".to_vec())], &[], None).unwrap();
        let mut archive = package::archive(&out).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned())
            .collect();
        assert_eq!(names, ["mimetype", "content.xml", "a.xml"]);
        assert_eq!(package::part(&out, "a.xml").as_deref(), Some(&b"<b/>"[..]));
    }

    #[test]
    fn an_attribute_is_found_by_both_its_namespace_and_its_name() {
        let root = format!(
            "<o:x xmlns:o=\"{OFFICE}\" xmlns:v=\"urn:v\" o:mimetype=\"m\" v:version=\"9\" \
             o:version=\"1.3\"/>"
        );
        assert_eq!(
            root_attribute(root.as_bytes(), OFFICE, "version").as_deref(),
            Some("1.3")
        );
    }

    #[test]
    fn only_what_is_inside_the_metadata_is_a_field_of_it() {
        let document = format!(
            "<o:d xmlns:o=\"{OFFICE}\"><o:other>x</o:other><o:meta><o:a>1</o:a><o:b/></o:meta></o:d>"
        );
        let mut seen = Vec::new();
        each_meta_field(document.as_bytes(), &mut |_, local, text| {
            seen.push(format!("{local}={text}"));
        })
        .unwrap();
        assert_eq!(seen, ["a=1", "b="]);
    }
}
