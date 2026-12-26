// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A table of contents: made from the outline, its entries generated blocks that link to their
//! headings, and made again whole when asked (`doc/table-of-contents.md`). The page numbers are
//! the caller's: pages are set by whoever measures text, so [`App::update_contents`] is handed
//! where each heading landed.

use grind_core::tr;
use std::collections::HashMap;

use crate::model::{Block, BlockId, BlockKind, Contents, Document, Generated, Run};
use crate::paragraph::{ParagraphProps, ParagraphStyle, TabStop};
use crate::{Action, App, Error, Result, Unchanged, sayable};

/// The automatic paragraph styles a table of contents made here wears: `Cgrind0` its title,
/// `Cgrind1` on its entries for each level.
const STYLE: &str = "Cgrind";

/// A heading's bookmark made for an entry to link to, LibreOffice's kind of name for one.
const ANCHOR: &str = "__RefHeading___Toc";

/// How far each level's entries are indented past the one above, in centimetres.
const STEP: f64 = 0.5;

impl App {
    /// Put a table of contents before block `at`: a `title`, then every heading down to `levels`
    /// with its page number, each a link to its heading. The page numbers are blank until
    /// [`App::update_contents`] is told where the headings are.
    pub fn insert_contents(&self, at: usize, levels: u32, title: &str) -> Result<()> {
        if !(1..=10).contains(&levels) {
            return Err(Error::Refused(tr!(
                "a table of contents lists levels 1 to 10, not {levels}",
                levels = levels
            )));
        }
        self.mutate(|state| {
            sayable(state, Some(tr!("a table of contents")))?;
            let doc = &mut state.doc;
            if at > doc.blocks.len() {
                return Err(Error::Refused(
                    tr!("that block is not in the document").to_owned(),
                ));
            }
            if doc
                .blocks
                .get(at)
                .is_some_and(|block| block.generated.is_some())
            {
                return Err(Error::Refused(
                    tr!("a table of contents cannot go inside another index").to_owned(),
                ));
            }
            declare_styles(doc, levels);
            let contents = Contents {
                levels,
                title: title.to_owned(),
                title_style: Some(format!("{STYLE}0")),
                styles: (1..=levels)
                    .map(|level| Some(format!("{STYLE}{level}")))
                    .collect(),
                links: Vec::new(),
                origin: None,
            };
            let index = next_index(doc);
            let mut anchors = Anchors::of(doc);
            let entries = made(doc, &contents, index, &|_| None, &mut anchors, &[]);
            let mut batch = anchors.actions;
            for (offset, block) in entries.into_iter().enumerate() {
                batch.push(Action::InsertBlock {
                    index: at + offset,
                    block: Box::new(block),
                });
            }
            Self::commit(state, Action::Batch(batch))
        })
    }

    /// Make every table of contents again from the outline as it is now, `page` saying which page
    /// number each heading is printed on. `false` when each was already what it would be made.
    pub fn update_contents(&self, page: &dyn Fn(BlockId) -> Option<String>) -> Result<bool> {
        let result = self.mutate(|state| {
            let doc = &mut state.doc;
            let tables = tables(doc);
            if tables.is_empty() {
                return Err(Unchanged);
            }
            let mut anchors = Anchors::of(doc);
            let mut replace = Vec::new();
            for (range, index, contents) in tables {
                declare_styles(doc, contents.levels);
                let old = doc.blocks[range.clone()].to_vec();
                let entries = made(doc, &contents, index, page, &mut anchors, &old);
                let same = entries.len() == range.len()
                    && entries
                        .iter()
                        .zip(&doc.blocks[range.clone()])
                        .all(|(new, old)| same_entry(new, old));
                if !same {
                    replace.push((range, entries));
                }
            }
            if anchors.actions.is_empty() && replace.is_empty() {
                return Err(Unchanged);
            }
            // Headings first, which moves nothing; then each table from the last, so the ranges
            // before it still hold.
            let mut batch = anchors.actions;
            for (range, entries) in replace.into_iter().rev() {
                for at in range.clone().rev() {
                    batch.push(Action::RemoveBlock { index: at });
                }
                for (offset, block) in entries.into_iter().enumerate() {
                    batch.push(Action::InsertBlock {
                        index: range.start + offset,
                        block: Box::new(block),
                    });
                }
            }
            Self::commit(state, Action::Batch(batch)).map_err(|_| Unchanged)
        });
        match result {
            Ok(()) => Ok(true),
            Err(Unchanged) if self.is_read_only() => Err(Error::ReadOnly),
            Err(Unchanged) => Ok(false),
        }
    }

    /// Whether the document has a table of contents that [`App::update_contents`] makes.
    pub fn has_contents(&self) -> bool {
        !tables(&self.state.read().unwrap().doc).is_empty()
    }
}

/// Every table of contents in `doc` that can be made again: its blocks, its index and how.
fn tables(doc: &Document) -> Vec<(std::ops::Range<usize>, u64, Contents)> {
    let mut out: Vec<(std::ops::Range<usize>, u64, Contents)> = Vec::new();
    for (at, block) in doc.blocks.iter().enumerate() {
        let Some(generated) = block.generated.as_deref() else {
            continue;
        };
        match out.last_mut() {
            Some((range, index, _)) if *index == generated.index && range.end == at => {
                range.end = at + 1;
            }
            _ => {
                if let Some(contents) = &generated.contents {
                    out.push((at..at + 1, generated.index, contents.clone()));
                }
            }
        }
    }
    out
}

fn next_index(doc: &Document) -> u64 {
    doc.blocks
        .iter()
        .filter_map(|block| block.generated.as_ref().map(|g| g.index))
        .max()
        .unwrap_or(0)
        + 1
}

/// Two entries alike but for their ids and whether one was read from the file.
fn same_entry(a: &Block, b: &Block) -> bool {
    let index = |block: &Block| block.generated.as_ref().map(|g| g.index);
    a.kind == b.kind && a.style == b.style && a.runs == b.runs && index(a) == index(b)
}

/// The bookmarks headings are given for entries to link to: one name per heading, however many
/// tables list it, and the actions that put them there.
struct Anchors {
    names: HashMap<usize, String>,
    taken: std::collections::HashSet<String>,
    next: usize,
    actions: Vec<Action>,
}

impl Anchors {
    fn of(doc: &Document) -> Self {
        Anchors {
            names: HashMap::new(),
            taken: doc.bookmarks.keys().cloned().collect(),
            next: 1,
            actions: Vec::new(),
        }
    }

    /// The name the heading at `at` is linked by: its own first bookmark, or one given it here.
    fn name(&mut self, at: usize, block: &Block) -> String {
        if let Some(name) = block.runs.iter().find_map(|run| match run {
            Run::Bookmark { name } => Some(name.clone()),
            _ => None,
        }) {
            return name;
        }
        if let Some(name) = self.names.get(&at) {
            return name.clone();
        }
        let name = loop {
            let name = format!("{ANCHOR}{}", self.next);
            self.next += 1;
            if self.taken.insert(name.clone()) {
                break name;
            }
        };
        let mut anchored = block.clone();
        anchored
            .runs
            .insert(0, Run::Bookmark { name: name.clone() });
        self.actions.push(Action::SetBlock {
            index: at,
            block: Box::new(anchored),
        });
        self.names.insert(at, name.clone());
        name
    }
}

/// The table's blocks: its title, then an entry per heading, each linking to its heading by the
/// bookmark `anchors` names it by. Each wears the style the `old` entries for its level wore —
/// a file's own, which its templates may not name — else the one `contents` says.
fn made(
    doc: &mut Document,
    contents: &Contents,
    index: u64,
    page: &dyn Fn(BlockId) -> Option<String>,
    anchors: &mut Anchors,
    old: &[Block],
) -> Vec<Block> {
    let worn = worn_styles(doc, contents, old);
    let places = crate::numbering::places(doc, doc.blocks.len());
    let mut entries: Vec<(u32, Option<String>, String, String, BlockId)> = Vec::new();
    for (at, block) in doc.blocks.iter().enumerate() {
        let BlockKind::Heading { level } = block.kind else {
            continue;
        };
        if block.generated.is_some() || level > contents.levels {
            continue;
        }
        let text = heading_text(block);
        if text.is_empty() {
            continue;
        }
        let label = places.get(at).and_then(|place| place.label.clone());
        let name = anchors.name(at, block);
        entries.push((level, label, text, name, block.id));
    }

    let generated = || {
        Some(Box::new(Generated {
            index,
            contents: Some(contents.clone()),
            carried: false,
        }))
    };
    let mut blocks = Vec::new();
    if !contents.title.is_empty() {
        let mut title = Block::new(doc.next_id(), BlockKind::Paragraph);
        title.style = worn
            .get(&0)
            .cloned()
            .or_else(|| contents.title_style.clone());
        title.runs.push(Run::plain(contents.title.clone()));
        title.generated = generated();
        blocks.push(title);
    }
    for (level, label, text, name, id) in entries {
        let mut entry = Block::new(doc.next_id(), BlockKind::Paragraph);
        entry.style = worn.get(&level).cloned().or_else(|| {
            contents
                .styles
                .get(level as usize - 1)
                .cloned()
                .flatten()
                .or_else(|| contents.styles.last().cloned().flatten())
        });
        let link = |text: String, style: Option<String>| Run::Text {
            text,
            style,
            props: crate::style::CharStyle::default(),
            href: Some(format!("#{name}")),
        };
        // The template's link style dresses the heading's text, not its number or page.
        match (
            label,
            contents.links.get(level as usize - 1).cloned().flatten(),
        ) {
            (Some(label), None) => entry.runs.push(link(format!("{label} {text}"), None)),
            (Some(label), style) => {
                entry.runs.push(link(format!("{label} "), None));
                entry.runs.push(link(text, style));
            }
            (None, style) => entry.runs.push(link(text, style)),
        }
        entry.runs.push(Run::Tab);
        if let Some(number) = page(id) {
            entry.runs.push(link(number, None));
        }
        entry.generated = generated();
        blocks.push(entry);
    }
    blocks
}

/// The style each level's `old` entries wore, found through the heading each links to; level 0
/// is the title's.
fn worn_styles(doc: &Document, contents: &Contents, old: &[Block]) -> HashMap<u32, String> {
    let mut worn = HashMap::new();
    let mut entries = old;
    if !contents.title.is_empty()
        && let Some((title, rest)) = old.split_first()
    {
        if let Some(style) = &title.style {
            worn.insert(0, style.clone());
        }
        entries = rest;
    }
    for entry in entries {
        let Some(style) = &entry.style else { continue };
        let level = entry.runs.iter().find_map(|run| match run {
            Run::Text {
                href: Some(href), ..
            } => {
                let id = doc.bookmarks.get(href.strip_prefix('#')?)?;
                match doc.block(doc.index_of(*id)?)?.kind {
                    BlockKind::Heading { level } => Some(level),
                    _ => None,
                }
            }
            _ => None,
        });
        if let Some(level) = level {
            worn.entry(level).or_insert_with(|| style.clone());
        }
    }
    worn
}

/// A heading's words, for its entry: its text, a tab or a line break read as a space, and nothing
/// that is not text.
fn heading_text(block: &Block) -> String {
    let mut text = String::new();
    for run in &block.runs {
        match run {
            Run::Text { text: t, .. } => text.push_str(t),
            Run::Tab | Run::Break => text.push(' '),
            _ => {}
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The styles [`STYLE`] names, put into the document's paragraph styles where it has none of
/// that name: the title larger and bold, each level's entries indented [`STEP`] past the one
/// above with a dotted right tab at the edge of the text for its page number.
fn declare_styles(doc: &mut Document, levels: u32) {
    let width = doc
        .page
        .unwrap_or_else(grind_core::page::PageGeometry::a4)
        .text_width()
        / 10.0;
    let mut styles: HashMap<String, ParagraphProps> = HashMap::new();
    styles.insert(
        format!("{STYLE}0"),
        ParagraphProps {
            font_size: Some("16pt".to_owned()),
            font_weight: Some("bold".to_owned()),
            margin_top: Some("0.42cm".to_owned()),
            margin_bottom: Some("0.21cm".to_owned()),
            keep_with_next: Some("always".to_owned()),
            ..ParagraphProps::default()
        },
    );
    for level in 1..=levels {
        let indent = STEP * f64::from(level - 1);
        styles.insert(
            format!("{STYLE}{level}"),
            ParagraphProps {
                margin_left: Some(format!("{indent:.2}cm")),
                margin_top: Some(if level == 1 { "0.21cm" } else { "0cm" }.to_owned()),
                margin_bottom: Some("0.05cm".to_owned()),
                font_weight: (level == 1).then(|| "bold".to_owned()),
                tab_stops: Some(vec![TabStop {
                    position: format!("{:.2}cm", (width - indent).max(0.0)),
                    kind: Some("right".to_owned()),
                    char: None,
                    leader: Some(".".to_owned()),
                }]),
                ..ParagraphProps::default()
            },
        );
    }
    for (name, props) in styles {
        doc.paragraph_styles
            .entry(name)
            .or_insert_with(|| ParagraphStyle {
                parent: None,
                props,
                automatic: true,
            });
    }
}

/// Whether a bookmark is one a table of contents links its entries to — made here or by
/// LibreOffice — which nobody named, and so is listed nowhere a person picks bookmarks.
pub(crate) fn is_anchor(name: &str) -> bool {
    name.starts_with("__RefHeading")
}

/// Whether `name` is one of the styles a table of contents made here wears, which a writer
/// declares when the file does not.
pub(crate) fn is_ours(name: &str) -> bool {
    name.strip_prefix(STYLE)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The `style:style` declaring one of [`is_ours`]'s styles, from the properties
/// [`declare_styles`] gave it.
pub(crate) fn declaration(name: &str, style: &ParagraphStyle) -> String {
    use std::fmt::Write;
    let props = &style.props;
    let mut paragraph = String::new();
    for (attribute, value) in [
        ("fo:margin-left", &props.margin_left),
        ("fo:margin-top", &props.margin_top),
        ("fo:margin-bottom", &props.margin_bottom),
        ("fo:keep-with-next", &props.keep_with_next),
    ] {
        if let Some(value) = value {
            let _ = write!(paragraph, " {attribute}=\"{value}\"");
        }
    }
    let mut stops = String::new();
    for stop in props.tab_stops.iter().flatten() {
        let _ = write!(
            stops,
            "<style:tab-stop style:position=\"{}\"{}{}/>",
            stop.position,
            stop.kind
                .as_ref()
                .map_or(String::new(), |kind| format!(" style:type=\"{kind}\"")),
            stop.leader.as_ref().map_or(String::new(), |leader| format!(
                " style:leader-style=\"dotted\" style:leader-text=\"{leader}\""
            )),
        );
    }
    let mut text = String::new();
    for (attribute, value) in [
        ("fo:font-size", &props.font_size),
        ("fo:font-weight", &props.font_weight),
    ] {
        if let Some(value) = value {
            let _ = write!(text, " {attribute}=\"{value}\"");
        }
    }
    let mut out = format!("<style:style style:name=\"{name}\" style:family=\"paragraph\">");
    if stops.is_empty() {
        let _ = write!(out, "<style:paragraph-properties{paragraph}/>");
    } else {
        let _ = write!(
            out,
            "<style:paragraph-properties{paragraph}><style:tab-stops>{stops}</style:tab-stops>\
             </style:paragraph-properties>"
        );
    }
    if !text.is_empty() {
        let _ = write!(out, "<style:text-properties{text}/>");
    }
    out.push_str("</style:style>");
    out
}

/// The `text:table-of-content-source` a table made here is written with: the title, and each
/// level's entry as LibreOffice's are — a link around the chapter number, the text, a dotted tab
/// to the right edge and the page number.
pub(crate) fn source_element(contents: &Contents) -> String {
    use std::fmt::Write;
    let esc = grind_core::odf::xml::esc;
    let mut out = format!(
        "<text:table-of-content-source text:outline-level=\"{}\">",
        contents.levels
    );
    let style = |s: &Option<String>| {
        s.as_ref().map_or(String::new(), |s| {
            format!(" text:style-name=\"{}\"", esc(s))
        })
    };
    let _ = write!(
        out,
        "<text:index-title-template{}>{}</text:index-title-template>",
        style(&contents.title_style),
        esc(&contents.title)
    );
    for level in 1..=contents.levels {
        let name = contents
            .styles
            .get(level as usize - 1)
            .cloned()
            .flatten()
            .unwrap_or_else(|| format!("{STYLE}{level}"));
        let link = style(&contents.links.get(level as usize - 1).cloned().flatten());
        let _ = write!(
            out,
            "<text:table-of-content-entry-template text:outline-level=\"{level}\" \
             text:style-name=\"{}\"><text:index-entry-link-start{link}/><text:index-entry-chapter/>\
             <text:index-entry-text/><text:index-entry-tab-stop style:type=\"right\" \
             style:leader-char=\".\"/><text:index-entry-page-number/><text:index-entry-link-end/>\
             </text:table-of-content-entry-template>",
            esc(&name)
        );
    }
    out.push_str("</text:table-of-content-source>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_numbered_styles_are_ours() {
        assert!(is_ours("Cgrind0") && is_ours("Cgrind10"));
        assert!(!is_ours("Cgrind") && !is_ours("Cgrindx") && !is_ours("Heading1"));
    }

    #[test]
    fn a_source_names_each_levels_own_styles() {
        let named = |names: [&str; 2]| names.map(|name| Some(name.to_owned())).to_vec();
        let xml = source_element(&Contents {
            levels: 3,
            title: "A & B".into(),
            title_style: Some("Top".into()),
            styles: named(["One", "Two"]),
            links: named(["L1", "L2"]),
            origin: None,
        });
        assert!(xml.contains(
            "<text:index-title-template text:style-name=\"Top\">A &amp; B</text:index-title-template>"
        ));
        let entries: Vec<&str> = xml
            .split("entry-template text:outline-level=")
            .skip(1)
            .map(|entry| &entry[..entry.find("/>").unwrap()])
            .collect();
        assert_eq!(
            entries,
            [
                "\"1\" text:style-name=\"One\"><text:index-entry-link-start text:style-name=\"L1\"",
                "\"2\" text:style-name=\"Two\"><text:index-entry-link-start text:style-name=\"L2\"",
                "\"3\" text:style-name=\"Cgrind3\"><text:index-entry-link-start",
            ]
        );
    }
}
