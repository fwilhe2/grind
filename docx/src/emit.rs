// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The read Word document, written as one flat ODF text document (`.fodt`).
//!
//! Why ODF and not the model (`doc/docx-import.md`'s first decision): a word-processing document's
//! look lives in named styles, automatic paragraph styles, list styles, a page layout and a master
//! page with a header — which `grind_text` reads and never writes, since a save carries them out
//! of the file it came from (R6). So the import writes that file, and `grind_text::read_bytes`
//! reads it like any other: from then on an import is indistinguishable from a document
//! LibreOffice wrote.
//!
//! Minimal (R3): no `meta`, no `settings`, no font declarations, and only styles something uses.
//! Deterministic: the same `.docx` imports to the same bytes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use grind_core::odf::xml::esc;

use crate::body::{At, Axis, Block, Image, Inline, Para, Run, Table, VMerge};
use crate::numbering::{self, Numbering};
use crate::props::{self, ParaProps, Props, Tab};
use crate::report::{Dropped, Report};
use crate::section::{Section, Which};
use crate::styles::{self, Kind, Styles};

/// Everything read from the package, ready to write.
pub struct Input<'a> {
    pub styles: &'a Styles,
    pub numbering: &'a Numbering,
    pub body: Vec<Block>,
    pub sections: Vec<Section>,
    /// Each section's page and the marginals in effect on it — its own references, or the
    /// section's before it (§17.10.5) — one per entry of `sections`.
    pub pages: Vec<Page>,
    pub footnotes: HashMap<String, Vec<Block>>,
    pub endnotes: HashMap<String, Vec<Block>>,
    pub note_formats: NoteFormats,
    /// Hidden bookmarks some hyperlink points at — kept; the rest of Word's `_`-names are not.
    pub anchors: HashSet<String>,
    /// `w:defaultTabStop`, in twips.
    pub default_tab: Option<i64>,
    /// Whether two paragraphs' spaces below and above add; Word's default keeps the larger.
    pub spaces_add: bool,
    /// `w:doNotUseHTMLParagraphAutoSpacing`: autospacing is Word's 5 pt, not HTML's 14.
    pub word_spacing: bool,
    /// `overrideTableStyleFontSizeAndJustification`: the default paragraph style's font size
    /// and alignment override a table style's like any other style's.
    pub table_style_overridden: bool,
    /// Every tracked change, by its index (`crate::body::Change`).
    pub changes: Vec<crate::body::Change>,
    /// Every comment, by id (`word/comments.xml`).
    pub comments: HashMap<String, Comment>,
    /// Each font's generic family, from `word/fontTable.xml`.
    pub fonts: Vec<(String, &'static str)>,
}

/// Each kind of note's `w:numFmt`, as `word/settings.xml` states it (`doc/docx-format.md` §2.5).
#[derive(Clone, Debug, Default)]
pub struct NoteFormats {
    pub footnotes: Option<String>,
    pub endnotes: Option<String>,
}

/// One comment: who, when, and what it says.
#[derive(Clone, Debug, Default)]
pub struct Comment {
    pub author: Option<String>,
    pub date: Option<String>,
    pub blocks: Vec<Block>,
}

/// A section's marginals: the default header and footer, and the first-page pair under
/// `w:titlePg`. Each is the part's name (so two sections showing the same header can share a
/// master page) and its blocks.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub header: Option<(String, Vec<Block>)>,
    pub footer: Option<(String, Vec<Block>)>,
    pub header_first: Option<(String, Vec<Block>)>,
    pub footer_first: Option<(String, Vec<Block>)>,
    /// The even-page pair, under `w:evenAndOddHeaders` — ODF's left pages.
    pub header_even: Option<(String, Vec<Block>)>,
    pub footer_even: Option<(String, Vec<Block>)>,
}

impl Page {
    fn parts(&self) -> [Option<&str>; 6] {
        [
            &self.header,
            &self.footer,
            &self.header_first,
            &self.footer_first,
            &self.header_even,
            &self.footer_even,
        ]
        .map(|m| m.as_ref().map(|(name, _)| name.as_str()))
    }
}

/// Write the document.
pub fn write(input: Input, report: &mut Report) -> String {
    let mut w = Writer {
        input: &input,
        report,
        paragraph_styles: BTreeMap::new(),
        text_styles: BTreeMap::new(),
        list_styles: BTreeMap::new(),
        tables: Vec::new(),
        cell_styles: BTreeMap::new(),
        row_styles: BTreeMap::new(),
        graphic_styles: BTreeMap::new(),
        lists_seen: HashSet::new(),
        outline_list: None,
        outline_levels: BTreeSet::new(),
        table_layer: ParaProps::default(),
        same_list: (false, false),
        footnotes: 0,
        endnotes: 0,
        notes_written: 0,
        comments_open: HashSet::new(),
        comments_written: HashSet::new(),
        in_note: false,
        contents_link: None,
        label_styles: BTreeMap::new(),
    };
    let mut body = String::new();
    // One master page per distinct page — the size, the margins and the marginals — in section
    // order; the first is `Standard`, which is the one a reader takes as the document's.
    let mut masters: Vec<usize> = Vec::new();
    let mut master_of: Vec<String> = Vec::new();
    for (k, section) in input.sections.iter().enumerate() {
        let page = input.pages.get(k).cloned().unwrap_or_default();
        let found = masters.iter().position(|&m| {
            input.sections[m].same_page(section)
                && input.sections[m].landscape == section.landscape
                && input.sections[m].page_numbers() == section.page_numbers()
                && input.pages.get(m).map_or_default(Page::parts) == page.parts()
        });
        let index = if let Some(index) = found {
            index
        } else {
            masters.push(k);
            masters.len() - 1
        };
        master_of.push(master_name(index));
    }
    if masters.is_empty() {
        masters.push(0);
    }
    let blocks = section_starts(&input.body, &input.sections, &master_of);
    w.outline_list = w.find_outline_list(&blocks);
    w.outline_levels = blocks
        .iter()
        .filter_map(|block| match block {
            Block::Para(para) => w.heading_number(para),
            Block::Table(_) => None,
        })
        .filter(|&(num, _)| Some(num) == w.outline_list)
        .map(|(_, ilvl)| ilvl)
        .collect();
    w.blocks(&mut body, &blocks, 3);
    // A document ends in a paragraph: Word always has one after a table, the oracle adds one
    // to a body that ends in a table or holds nothing (`doc/docx-format.md` §2.6), and a body
    // with no block at all is a document with nowhere for a caret to be.
    if matches!(blocks.last(), None | Some(Block::Table(_))) {
        body.push_str("   <text:p/>\n");
        w.report.paragraphs += 1;
    }
    w.report.styles = input
        .styles
        .by_id
        .values()
        .filter(|s| matches!(s.kind, Kind::Paragraph | Kind::Character))
        .count();

    // The marginals are written after the body so their styles join the same pools; they go
    // into the master pages, which are written last.
    let mut master_pages = String::new();
    for (index, &k) in masters.iter().enumerate() {
        let page = input.pages.get(k).cloned().unwrap_or_default();
        let _ = writeln!(
            master_pages,
            "  <style:master-page style:name=\"{}\" style:page-layout-name=\"pm{}\">",
            master_name(index),
            index + 1
        );
        // The schema's order, and its rule that a left or first-page variant needs the
        // default before it (rng:12140): a document with only a first-page header gets a
        // default one that is not displayed.
        for (kind, default, left, first) in [
            (
                "header",
                &page.header,
                &page.header_even,
                &page.header_first,
            ),
            (
                "footer",
                &page.footer,
                &page.footer_even,
                &page.footer_first,
            ),
        ] {
            if default.is_none() && (left.is_some() || first.is_some()) {
                let _ = writeln!(master_pages, "   <style:{kind} style:display=\"false\"/>");
            }
            for (tag, marginal) in [
                (kind.to_owned(), default),
                (format!("{kind}-left"), left),
                (format!("{kind}-first"), first),
            ] {
                if let Some((_, blocks)) = marginal {
                    let _ = writeln!(master_pages, "   <style:{tag}>");
                    w.blocks(&mut master_pages, blocks, 4);
                    let _ = writeln!(master_pages, "   </style:{tag}>");
                }
            }
        }
        master_pages.push_str("  </style:master-page>\n");
    }

    let mut out = String::new();
    out.push_str(PROLOG);
    // Word keeps a tab stop past the right margin (`doc/docx-format.md` §3.6), keeps the larger
    // of a paragraph's space below and the next one's above (§3.5), and sets endnotes straight
    // after the text (§2.9).
    let mut settings = String::from(
        "<config:config-item config:name=\"TabOverMargin\" config:type=\"boolean\">true</config:config-item>",
    );
    if !input.spaces_add {
        settings.push_str("<config:config-item config:name=\"AddParaTableSpacing\" config:type=\"boolean\">false</config:config-item>");
    }
    if w.endnotes > 0 {
        settings.push_str("<config:config-item config:name=\"ContinuousEndnotes\" config:type=\"boolean\">true</config:config-item>");
    }
    let _ = writeln!(
        out,
        " <office:settings><config:config-item-set config:name=\"ooo:configuration-settings\">{settings}</config:config-item-set></office:settings>"
    );
    if !input.fonts.is_empty() {
        out.push_str(" <office:font-face-decls>\n");
        for (name, generic) in &input.fonts {
            let _ = writeln!(
                out,
                "  <style:font-face style:name=\"{}\" svg:font-family=\"{}\" style:font-family-generic=\"{generic}\"/>",
                esc(name),
                esc(&props::family(name))
            );
        }
        out.push_str(" </office:font-face-decls>\n");
    }
    out.push_str(" <office:styles>\n");
    w.default_style(&mut out);
    w.named_styles(&mut out);
    if let Some(name) = &w.contents_link {
        let _ = writeln!(
            out,
            "  <style:style style:name=\"{name}\" style:display-name=\"Index Link\" style:family=\"text\"/>"
        );
    }
    w.label_styles(&mut out);
    w.outline_style(&mut out);
    out.push_str(" </office:styles>\n");
    out.push_str(" <office:automatic-styles>\n");
    for (index, &k) in masters.iter().enumerate() {
        let section = input.sections.get(k).cloned().unwrap_or_default();
        let page = input.pages.get(k).cloned().unwrap_or_default();
        Writer::page_layout(&mut out, &section, &page, index + 1);
    }
    w.automatic_styles(&mut out);
    out.push_str(" </office:automatic-styles>\n");
    out.push_str(" <office:master-styles>\n");
    out.push_str(&master_pages);
    out.push_str(" </office:master-styles>\n");
    out.push_str(" <office:body>\n  <office:text>\n");
    // Every tracked change, ahead of the text that marks where each one is (rng:15730).
    if !input.changes.is_empty() {
        out.push_str("   <text:tracked-changes>\n");
        for (n, change) in input.changes.iter().enumerate() {
            let mut info = String::from("<office:change-info>");
            let _ = write!(
                info,
                "<dc:creator>{}</dc:creator>",
                esc(change.author.as_deref().unwrap_or(""))
            );
            // `dc:date` is required in a change's info (rng:7652); a change Word did not date
            // is given none rather than an invented one — the epoch says "unknown" in a way a
            // reader can tell.
            let date = change
                .date
                .as_deref()
                .filter(|d| is_date_time(d))
                .unwrap_or("1970-01-01T00:00:00");
            let _ = write!(
                info,
                "<dc:date>{}</dc:date></office:change-info>",
                esc(date)
            );
            let _ = write!(
                out,
                "    <text:changed-region xml:id=\"ct{n}\" text:id=\"ct{n}\">"
            );
            match &change.deleted {
                None => {
                    let _ = write!(out, "<text:insertion>{info}</text:insertion>");
                }
                Some(text) => {
                    let mut p = String::new();
                    let mut space = true;
                    encode(&mut p, text, &mut space);
                    let _ = write!(
                        out,
                        "<text:deletion>{info}<text:p>{p}</text:p></text:deletion>"
                    );
                }
            }
            out.push_str("</text:changed-region>\n");
        }
        out.push_str("   </text:tracked-changes>\n");
        w.report.changes = input.changes.len();
    }
    out.push_str(&body);
    out.push_str("  </office:text>\n </office:body>\n</office:document>\n");
    let unanchored = input
        .comments
        .keys()
        .filter(|id| !w.comments_written.contains(*id))
        .count();
    w.report.drop_many(Dropped::Comment, unanchored);
    out
}

const PROLOG: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
"#;

/// The `n`th master page's name: `Standard` first, as every ODF producer names the default one.
fn master_name(n: usize) -> String {
    match n {
        0 => "Standard".to_owned(),
        n => format!("Section{}", n + 1),
    }
}

/// Mark every block that begins a section starting on a new page — and drop the empty
/// paragraph that does nothing but close a section, as the oracle does (`doc/docx-format.md`
/// §5.3): in Word it is where the section break is drawn, an empty line that was never text.
///
/// And the first block of a section whose master page differs from the one before it names its
/// own (`Para::master_page`), which is how ODF starts a page on a different page style; so does
/// that of a section restarting its page numbers, with the number (`Para::page_number`).
fn section_starts(blocks: &[Block], sections: &[Section], masters: &[String]) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    let mut ended = 0;
    let mut pending = false;
    let last = blocks.len().saturating_sub(1);
    // Whether nothing has been read of the current section before this block.
    let mut fresh = true;
    // The master page a block starting a section has to name, until one has named it, and the
    // number its page takes.
    let mut new_master: Option<String> = None;
    let restart = |section: usize, new_master: &mut Option<String>| {
        let start = sections.get(section).and_then(|s| s.page_start)?;
        if new_master.is_none() {
            new_master.clone_from(&masters.get(section).cloned());
        }
        Some(start)
    };
    let mut number = restart(0, &mut new_master);
    for (i, block) in blocks.iter().enumerate() {
        let mut block = block.clone();
        let section_is_empty = std::mem::replace(&mut fresh, false);
        match &mut block {
            Block::Para(p) => {
                p.page_break_before |= std::mem::take(&mut pending);
                if p.master_page.is_none() {
                    p.master_page = new_master.take();
                }
                p.page_number = p.page_number.or(number.take());
                if p.facts.section.is_some() {
                    fresh = true;
                    ended += 1;
                    pending = sections.get(ended).is_some_and(Section::starts_a_page);
                    if let (Some(now), Some(next)) = (masters.get(ended - 1), masters.get(ended))
                        && now != next
                    {
                        new_master = Some(next.clone());
                    }
                    number = restart(ended, &mut new_master);
                    // Not when it is the whole of its section, which would leave the section with
                    // nothing in it: the oracle keeps that one.
                    if i < last && p.inlines.is_empty() && !section_is_empty {
                        // A page it was itself to start passes on to what follows.
                        pending |= p.page_break_before;
                        continue;
                    }
                }
            }
            Block::Table(t) => {
                t.page_break_before |= std::mem::take(&mut pending);
                if t.master_page.is_none() {
                    t.master_page = new_master.take();
                }
                t.page_number = t.page_number.or(number.take());
            }
        }
        out.push(block);
    }
    out
}

struct Writer<'i, 'r> {
    input: &'i Input<'i>,
    report: &'r mut Report,
    /// Automatic paragraph styles: (parent, properties) → name.
    /// Automatic paragraph styles: (parent, properties, master page) → name.
    paragraph_styles: BTreeMap<(Option<String>, ParaProps, Option<String>), String>,
    text_styles: BTreeMap<(Option<String>, Props), String>,
    /// numId → list style name.
    list_styles: BTreeMap<i64, String>,
    /// Each table's automatic styles, written in order.
    tables: Vec<String>,
    cell_styles: BTreeMap<Props, String>,
    row_styles: BTreeMap<Props, String>,
    /// Automatic graphic styles: their properties' attributes → name.
    graphic_styles: BTreeMap<String, String>,
    /// The list that numbers the headings ([`Writer::find_outline_list`]).
    outline_list: Option<i64>,
    /// The outline levels it numbers a heading at: only these place a label, so a heading Word
    /// left unnumbered at any other level keeps its own indent.
    outline_levels: BTreeSet<i64>,
    /// The character style a table of contents' links name, once one is written.
    contents_link: Option<String>,
    /// The named character style each numbered level's label is set in, by list and level,
    /// where the level states run properties (`doc/docx-format.md` §4.9).
    label_styles: BTreeMap<(i64, usize), String>,
    /// What the style of the table being written gives the paragraphs in the cell being
    /// written: its own paragraph and run properties, with its conditions' for the cell over them.
    table_layer: ParaProps,
    /// Whether the paragraph being written follows and is followed by an item of its own list,
    /// which takes its autospacing away on that side (`doc/docx-format.md` §3.7).
    same_list: (bool, bool),
    /// The lists already opened once, by numId — a later one continues it.
    lists_seen: HashSet<i64>,
    footnotes: usize,
    endnotes: usize,
    /// Every note written so far, numbered or not — what keeps each one's `text:id` unique.
    notes_written: usize,
    /// Comments whose range has been opened, so their end is written and no other.
    comments_open: HashSet<String>,
    /// Comments written, so one the body never anchors — a reply with no range of its own — is
    /// counted rather than lost without a word.
    comments_written: HashSet<String>,
    in_note: bool,
}

/// Indentation, `n` levels deep — the body's own blocks at three, as the text writer indents.
fn pad(n: usize) -> String {
    " ".repeat(n)
}

impl Writer<'_, '_> {
    fn styles(&self) -> &Styles {
        self.input.styles
    }

    // ---- blocks ----

    fn blocks(&mut self, out: &mut String, blocks: &[Block], depth: usize) {
        // The lists open around the current position, outermost first: each one's numId.
        let mut open: Vec<i64> = Vec::new();
        let lists: Vec<Option<i64>> = blocks
            .iter()
            .map(|block| match block {
                Block::Para(para) => self.list_item(para).map(|(num, _)| num),
                Block::Table(_) => None,
            })
            .collect();
        for (at, block) in blocks.iter().enumerate() {
            let list = lists[at];
            let same = |other: Option<&Option<i64>>| list.is_some() && other == Some(&list);
            self.same_list = (
                same(at.checked_sub(1).and_then(|before| lists.get(before))),
                same(lists.get(at + 1)),
            );
            match block {
                Block::Para(para) => {
                    let item = self.list_item(para);
                    if let Some((num, level)) = item {
                        let want = level + 1;
                        if open.first().is_some_and(|first| *first != num) {
                            close_lists(out, &mut open, 0, depth);
                        }
                        if open.len() > want {
                            close_lists(out, &mut open, want, depth);
                        }
                        if open.len() == want {
                            let at = depth + 2 * want - 1;
                            let _ = writeln!(out, "{}</text:list-item>", pad(at));
                            let _ = writeln!(out, "{}<text:list-item>", pad(at));
                        }
                        while open.len() < want {
                            let at = depth + 2 * open.len();
                            let attributes = if open.is_empty() {
                                self.list_attributes(num)
                            } else {
                                String::new()
                            };
                            let _ = writeln!(out, "{}<text:list{attributes}>", pad(at));
                            let _ = writeln!(out, "{}<text:list-item>", pad(at + 1));
                            open.push(num);
                        }
                        self.report.list_items += 1;
                        self.paragraph(out, para, depth + 2 * want);
                    } else {
                        close_lists(out, &mut open, 0, depth);
                        self.paragraph(out, para, depth);
                    }
                }
                Block::Table(table) => {
                    close_lists(out, &mut open, 0, depth);
                    self.table(out, table, depth);
                }
            }
        }
        close_lists(out, &mut open, 0, depth);
    }

    /// `(numId, ilvl)` for a paragraph that is a list item — numbered directly or by its style,
    /// with a numbering definition to show. A heading is one only when a list other than the
    /// headings' own numbers it.
    fn list_item(&self, para: &Para) -> Option<(i64, usize)> {
        let (num, level) = self.numbering_of(para)?;
        let num = num?;
        if num == 0 || !self.input.numbering.lists.contains_key(&num) {
            return None;
        }
        if let Some(outline) = self.outline(para) {
            // A heading keeps its level. Numbered by the list that numbers the headings
            // (`outline_list`) at its own level, the outline numbering shows its number; by any
            // other, it is written inside that list, which numbers it instead
            // (`doc/odt-format.md` §5c fact 23) — unless it shows nothing anyway, which is how a
            // document with outline numbering switched off says it.
            let (num, ilvl) = self.heading_number(para)?;
            return (!self.by_outline(num, ilvl, outline)).then_some((num, ilvl as usize));
        }
        Some((num, level.unwrap_or(0).clamp(0, 8) as usize))
    }

    /// The opening attributes of a list: its style, and either an `xml:id` the first time this
    /// numbering is used or a `text:continue-list` naming that one — Word counts on across a
    /// paragraph that interrupts a list, and so must the document.
    fn list_attributes(&mut self, num: i64) -> String {
        let style = self.list_style(num);
        let id = format!("list{num}");
        if self.lists_seen.insert(num) {
            format!(" xml:id=\"{id}\" text:style-name=\"{style}\"")
        } else {
            format!(" text:style-name=\"{style}\" text:continue-list=\"{id}\"")
        }
    }

    fn list_style(&mut self, num: i64) -> String {
        let next = self.list_styles.len() + 1;
        self.list_styles
            .entry(num)
            .or_insert_with(|| format!("L{next}"))
            .clone()
    }

    /// A paragraph's `(numId, ilvl)`: each half its own if it states it, else its style
    /// chain's — and a level stated nowhere is the one the list itself ties to the paragraph's
    /// style (`w:lvl/w:pStyle`), or the first.
    fn numbering_of(&self, para: &Para) -> Option<(Option<i64>, Option<i64>)> {
        let style = self.style_id(para);
        let from_style = style.as_deref().and_then(|s| self.styles().numbering(s));
        let direct = para.facts.numbering;
        let num = direct
            .and_then(|(n, _)| n)
            .or_else(|| from_style.and_then(|(n, _)| n));
        let mut level = direct
            .and_then(|(_, l)| l)
            .or_else(|| from_style.and_then(|(_, l)| l));
        if direct.is_none() && from_style.is_none() {
            return None;
        }
        if level.is_none()
            && let (Some(num), Some(style)) = (num, style.as_deref())
        {
            level = self
                .input
                .numbering
                .lists
                .get(&num)
                .and_then(|list| {
                    list.levels
                        .iter()
                        .position(|l| l.style.as_deref() == Some(style))
                })
                .map(|i| i as i64);
        }
        Some((num, level))
    }

    /// The numbering a heading carries, `(numId, ilvl)`, shown — directly or by its style.
    fn heading_number(&self, para: &Para) -> Option<(i64, i64)> {
        self.outline(para)?;
        let (num, level) = self.numbering_of(para)?;
        let num = num.filter(|n| *n != 0)?;
        let ilvl = level.unwrap_or(0).clamp(0, 8);
        self.input
            .numbering
            .lists
            .get(&num)?
            .shows(ilvl as usize)
            .then_some((num, ilvl))
    }

    /// Whether the outline numbering is what numbers a heading at `outline` that Word numbers
    /// with list `num` at `ilvl`.
    fn by_outline(&self, num: i64, ilvl: i64, outline: i64) -> bool {
        self.outline_list == Some(num) && ilvl == outline
    }

    /// The list that numbers the document's headings, if one does consistently: the one most
    /// headings are numbered by, every one of them at the list level of its own outline level.
    /// It becomes ODF's outline numbering (`text:outline-style`), which numbers headings by
    /// level — the shape Word's numbered headings have.
    fn find_outline_list(&self, blocks: &[Block]) -> Option<i64> {
        let mut counts: BTreeMap<i64, (usize, bool)> = BTreeMap::new();
        for block in blocks {
            let Block::Para(para) = block else { continue };
            let (Some((num, ilvl)), Some(outline)) =
                (self.heading_number(para), self.outline(para))
            else {
                continue;
            };
            let entry = counts.entry(num).or_insert((0, true));
            entry.0 += 1;
            entry.1 &= ilvl == outline;
        }
        counts
            .into_iter()
            .filter(|(_, (_, consistent))| *consistent)
            .max_by_key(|(num, (count, _))| (*count, std::cmp::Reverse(*num)))
            .map(|(num, _)| num)
    }

    /// The space autospacing leaves: 14 pt, or 5 pt where the document asks for Word's spacing
    /// rather than HTML's (`doc/docx-format.md` §3.7).
    fn auto_spacing(&self) -> &'static str {
        if self.input.word_spacing {
            "5pt"
        } else {
            "14pt"
        }
    }

    /// Whether the outline numbering would number a heading at `outline` that Word did not.
    fn unnumbered_at_numbered_level(&self, para: &Para, outline: i64) -> bool {
        let Some(list) = self
            .outline_list
            .and_then(|n| self.input.numbering.lists.get(&n))
        else {
            return false;
        };
        list.shows(outline as usize)
            && self
                .heading_number(para)
                .is_none_or(|(num, ilvl)| !self.by_outline(num, ilvl, outline))
    }

    /// The paragraph's style id: its own, or the document's default paragraph style.
    fn style_id(&self, para: &Para) -> Option<String> {
        para.facts
            .style
            .clone()
            .filter(|id| self.styles().get(id).is_some())
            .or_else(|| self.styles().default_paragraph.clone())
    }

    /// The paragraph's outline level, 0-based, if it is a heading. An illegal level stated on
    /// the paragraph is ignored, so its style's counts (`doc/docx-format.md` §3.2).
    fn outline(&self, para: &Para) -> Option<i64> {
        match para.facts.outline.filter(|level| (0..=9).contains(level)) {
            Some(level) => (0..9).contains(&level).then_some(level),
            None => self
                .style_id(para)
                .and_then(|id| self.styles().outline(&id)),
        }
    }

    fn paragraph(&mut self, out: &mut String, para: &Para, depth: usize) {
        let style_id = self.style_id(para);
        let named = style_id
            .as_deref()
            .and_then(|id| self.styles().odf_name(id))
            .map(str::to_owned);
        let mut direct = para.facts.props.clone();
        // A table style is under the paragraph's own style chain and over the document's
        // defaults (`doc/docx-format.md` §6.4), but the default paragraph style's 11 or 12 points
        // and left alignment do not override it (§6.7).
        if !self.table_layer.is_empty() {
            let chain = style_id
                .as_deref()
                .map_or_default(|id| styles::resolved(self.styles(), id));
            let exempt = !self.input.table_style_overridden
                && style_id.is_some()
                && style_id == self.styles().default_paragraph;
            let table = &self.table_layer;
            for (own, stated, layer) in [
                (&mut direct.para, &chain.para, &table.para),
                (&mut direct.text, &chain.text, &table.text),
            ] {
                for (key, value) in &layer.0 {
                    let yields = match stated.get(key) {
                        None => true,
                        Some(stated) => exempt && yields_to_table_style(key, stated),
                    };
                    if yields && own.get(key).is_none() {
                        own.set(key, value.clone());
                    }
                }
            }
        }
        let mut under = self.styles().defaults.clone();
        under.para.layer(&self.table_layer.para);
        if let Some(id) = style_id.as_deref() {
            under.layer(&styles::resolved(self.styles(), id));
        }
        complete_spacing(&mut direct.para, &under.para);
        for (key, same) in [
            ("fo:margin-top", self.same_list.0),
            ("fo:margin-bottom", self.same_list.1),
        ] {
            let stated = direct.para.get(key).or_else(|| under.para.get(key));
            if same && stated == Some(props::AUTO_SPACING) {
                direct.para.set(key, "0pt");
            }
        }
        if para.page_break_before {
            direct.para.set("fo:break-before", "page");
        }
        if let Some(number) = para.page_number {
            direct.para.set("style:page-number", number.to_string());
        }
        // A heading the outline numbering would number and Word did not stays unnumbered; one
        // inside a list is the list's to number. Such a list header takes its outline level's
        // indents where it states none of its own (`doc/odt-format.md` §5c fact 20), and Word
        // gave it none.
        let header = self
            .outline(para)
            .is_some_and(|level| self.unnumbered_at_numbered_level(para, level))
            && self.list_item(para).is_none();
        if header {
            for key in ["fo:margin-left", "fo:text-indent"] {
                if direct.para.get(key).is_none() {
                    let word = under.para.get(key).unwrap_or("0pt").to_owned();
                    direct.para.set(key, word);
                }
            }
        }
        direct.tabs = self.tab_stops(style_id.as_deref(), style_id.as_deref(), &direct);
        let style = if direct.is_empty() && para.master_page.is_none() {
            named
        } else {
            Some(self.paragraph_style(named, direct, para.master_page.clone()))
        };
        let (tag, level) = match self.outline(para) {
            Some(level) => {
                self.report.headings += 1;
                ("text:h", Some(level + 1))
            }
            None => ("text:p", None),
        };
        self.report.paragraphs += 1;
        let _ = write!(out, "{}<{tag}", pad(depth));
        if let Some(style) = &style {
            let _ = write!(out, " text:style-name=\"{}\"", esc(style));
        }
        if let Some(level) = level {
            let _ = write!(out, " text:outline-level=\"{level}\"");
            if header {
                out.push_str(" text:is-list-header=\"true\"");
            }
        }
        let mut content = String::new();
        self.inlines(&mut content, &para.inlines);
        if content.is_empty() {
            out.push_str("/>\n");
        } else {
            let _ = writeln!(out, ">{content}</{tag}>");
        }
    }

    /// The tab stops to write on a paragraph or style that resolves as `here` plus `direct`,
    /// over one that resolves as `under`; `None` where those inherited still stand. A Word stop
    /// adds to the stops inherited and is measured from the page margin, an ODF one replaces
    /// them and is measured from the indent (`doc/docx-format.md` §3.4), so the whole list is
    /// written wherever the stops or the indent change.
    fn tab_stops(
        &self,
        under: Option<&str>,
        here: Option<&str>,
        direct: &ParaProps,
    ) -> Option<Vec<Tab>> {
        let resolve = |style: Option<&str>, direct: &ParaProps| {
            let mut resolved = self.styles().defaults.clone();
            if let Some(style) = style {
                resolved.layer(&styles::resolved(self.styles(), style));
            }
            resolved.layer(direct);
            let indent = resolved
                .para
                .get("fo:margin-left")
                .and_then(points)
                .map_or(0, |pt| (pt * 20.0).round() as i64);
            (resolved.tabs.unwrap_or_default(), indent)
        };
        let (inherited, from) = resolve(under, &ParaProps::default());
        let (tabs, indent) = resolve(here, direct);
        let changed = direct.tabs.is_some() || indent != from;
        (changed && !(tabs.is_empty() && inherited.is_empty())).then(|| shift_tabs(&tabs, indent))
    }

    fn paragraph_style(
        &mut self,
        parent: Option<String>,
        props: ParaProps,
        master: Option<String>,
    ) -> String {
        let next = self.paragraph_styles.len() + 1;
        self.paragraph_styles
            .entry((parent, props, master))
            .or_insert_with(|| format!("P{next}"))
            .clone()
    }

    fn text_style(&mut self, run: &Run) -> Option<String> {
        let parent = run
            .style
            .as_deref()
            .and_then(|id| self.styles().odf_name(id))
            .map(str::to_owned);
        if run.props.is_empty() {
            return parent;
        }
        let next = self.text_styles.len() + 1;
        Some(
            self.text_styles
                .entry((parent, run.props.clone()))
                .or_insert_with(|| format!("T{next}"))
                .clone(),
        )
    }

    // ---- inlines ----

    fn inlines(&mut self, out: &mut String, inlines: &[Inline]) {
        // Group by hyperlink: a `text:a` around every stretch of runs naming the same target.
        fn run_of(inline: &Inline) -> Option<&Run> {
            match inline {
                Inline::Text(_, run)
                | Inline::Tab(run)
                | Inline::Break(run)
                | Inline::PageNumber(run)
                | Inline::PageCount(run) => Some(run),
                _ => None,
            }
        }
        let href_of = |inline: &Inline| run_of(inline).and_then(|run| run.href.clone());
        // Whether the last character written was a space, or nothing yet — a space there must
        // be `text:s`, because XML collapses it (`doc/odt-format.md` §3.3).
        let mut space = true;
        let mut i = 0;
        while i < inlines.len() {
            let href = href_of(&inlines[i]);
            let mut j = i + 1;
            while j < inlines.len() && href.is_some() && href_of(&inlines[j]) == href {
                j += 1;
            }
            let mut span = false;
            if let Some(href) = &href {
                let _ = write!(
                    out,
                    "<text:a xlink:type=\"simple\" xlink:href=\"{}\">",
                    esc(href)
                );
                // A link whose text names a style that states nothing is drawn as its text is:
                // the style goes on a span, which a document carries through an edit.
                if inlines[i..j]
                    .iter()
                    .any(|inline| run_of(inline).is_some_and(|run| run.contents))
                {
                    let styles = self.input.styles;
                    #[expect(
                        clippy::maybe_infinite_iter,
                        reason = "finitely many names are taken, so one is free"
                    )]
                    let name = self.contents_link.get_or_insert_with(|| {
                        let taken: HashSet<String> = styles
                            .odf_names
                            .values()
                            .map(|n| n.to_ascii_lowercase())
                            .collect();
                        std::iter::once("Index_20_Link".to_owned())
                            .chain((2..).map(|n| format!("Index_20_Link_{n}")))
                            .find(|name| !taken.contains(&name.to_ascii_lowercase()))
                            .expect("a name not taken")
                    });
                    let _ = write!(out, "<text:span text:style-name=\"{name}\">");
                    span = true;
                }
            }
            for inline in &inlines[i..j] {
                self.inline(out, inline, &mut space);
            }
            if span {
                out.push_str("</text:span>");
            }
            if href.is_some() {
                out.push_str("</text:a>");
            }
            i = j;
        }
    }

    fn inline(&mut self, out: &mut String, inline: &Inline, space: &mut bool) {
        match inline {
            Inline::Text(text, run) => {
                let style = self.text_style(run);
                let mut body = String::new();
                encode(&mut body, text, space);
                match style {
                    Some(style) => {
                        let _ = write!(
                            out,
                            "<text:span text:style-name=\"{}\">{body}</text:span>",
                            esc(&style)
                        );
                    }
                    None => out.push_str(&body),
                }
            }
            Inline::Tab(_) => {
                out.push_str("<text:tab/>");
                *space = false;
            }
            Inline::Break(_) => {
                out.push_str("<text:line-break/>");
                *space = true;
            }
            Inline::PageBreak => {}
            Inline::Bookmark(name) => {
                if !name.starts_with('_') || self.input.anchors.contains(name) {
                    let _ = write!(out, "<text:bookmark text:name=\"{}\"/>", esc(name));
                }
            }
            Inline::PageNumber(run) | Inline::PageCount(run) => {
                let tag = if matches!(inline, Inline::PageNumber(_)) {
                    "text:page-number"
                } else {
                    "text:page-count"
                };
                let field = format!("<{tag} text:select-page=\"current\">1</{tag}>");
                let field = if tag == "text:page-count" {
                    format!("<{tag}>1</{tag}>")
                } else {
                    field
                };
                match self.text_style(run) {
                    Some(style) => {
                        let _ = write!(
                            out,
                            "<text:span text:style-name=\"{}\">{field}</text:span>",
                            esc(&style)
                        );
                    }
                    None => out.push_str(&field),
                }
                *space = false;
            }
            Inline::Note {
                endnote,
                id,
                run,
                mark,
            } => self.note(out, *endnote, id, run, mark.as_deref(), space),
            Inline::InsertStart(n) => {
                let _ = write!(out, "<text:change-start text:change-id=\"ct{n}\"/>");
            }
            Inline::InsertEnd(n) => {
                let _ = write!(out, "<text:change-end text:change-id=\"ct{n}\"/>");
            }
            Inline::Deleted(n) => {
                let _ = write!(out, "<text:change text:change-id=\"ct{n}\"/>");
            }
            Inline::CommentStart(id) => self.comment(out, id, true),
            Inline::CommentAt(id) => self.comment(out, id, false),
            Inline::CommentEnd(id) => {
                if self.comments_open.remove(id) {
                    let _ = write!(
                        out,
                        "<office:annotation-end office:name=\"{}\"/>",
                        comment_name(id)
                    );
                }
            }
            Inline::Image(image) => {
                self.image(out, image);
                *space = false;
            }
        }
    }

    fn note(
        &mut self,
        out: &mut String,
        endnote: bool,
        id: &str,
        run: &Run,
        mark: Option<&str>,
        space: &mut bool,
    ) {
        // A note inside a note is not valid ODF (rng:8465 excludes it), and Word does not write
        // one either; a malformed file's is dropped rather than nested.
        if self.in_note {
            return;
        }
        let notes = if endnote {
            &self.input.endnotes
        } else {
            &self.input.footnotes
        };
        let Some(blocks) = notes.get(id) else {
            return;
        };
        let mut blocks = blocks.clone();
        trim_leading_space(&mut blocks);
        // A note with a mark of its own takes no number, and the next numbered one carries on
        // from the last (measured, `doc/docx-format.md` §2.5).
        let mark = mark.filter(|m| !m.is_empty());
        self.notes_written += 1;
        let number = self.notes_written;
        let class = if endnote { "endnote" } else { "footnote" };
        let citation = match mark {
            Some(mark) => mark.to_owned(),
            None if endnote => {
                self.endnotes += 1;
                let format = self.input.note_formats.endnotes.as_deref();
                count(self.endnotes, format.unwrap_or("lowerRoman"))
            }
            None => {
                self.footnotes += 1;
                let format = self.input.note_formats.footnotes.as_deref();
                count(self.footnotes, format.unwrap_or("decimal"))
            }
        };
        self.report.notes += 1;
        let prefix = if endnote { "edn" } else { "ftn" };
        let style = self.text_style(run);
        if let Some(style) = &style {
            let _ = write!(out, "<text:span text:style-name=\"{}\">", esc(style));
        }
        let label = match mark {
            Some(mark) => format!(" text:label=\"{}\"", esc(mark)),
            None => String::new(),
        };
        let _ = write!(
            out,
            "<text:note text:id=\"{prefix}{number}\" text:note-class=\"{class}\">\
             <text:note-citation{label}>{}</text:note-citation><text:note-body>",
            esc(&citation)
        );
        self.in_note = true;
        let mut body = String::new();
        self.blocks(&mut body, &blocks, 0);
        self.in_note = false;
        // A note body is written on one line: whitespace between its paragraphs would be text
        // in the paragraph that holds the note.
        for line in body.lines() {
            out.push_str(line.trim_start());
        }
        out.push_str("</text:note-body></text:note>");
        if style.is_some() {
            out.push_str("</text:span>");
        }
        *space = false;
    }

    /// `office:annotation` (rng:7787) — named, when an end will follow, so the two bound a range.
    fn comment(&mut self, out: &mut String, id: &str, ranged: bool) {
        // A comment on a footnote's text, or on another comment's: ODF has room for one, and
        // the text model's notes and comments are read as text, so it is counted rather than
        // nested where nothing would show it.
        if self.in_note {
            self.report.drop_one(Dropped::Comment);
            return;
        }
        let Some(comment) = self.input.comments.get(id) else {
            self.report.drop_one(Dropped::Comment);
            return;
        };
        self.report.comments += 1;
        self.comments_written.insert(id.to_owned());
        out.push_str("<office:annotation");
        if ranged {
            let _ = write!(out, " office:name=\"{}\"", comment_name(id));
            self.comments_open.insert(id.to_owned());
        }
        out.push('>');
        if let Some(author) = &comment.author {
            let _ = write!(out, "<dc:creator>{}</dc:creator>", esc(author));
        }
        if let Some(date) = comment.date.as_deref().filter(|d| is_date_time(d)) {
            let _ = write!(out, "<dc:date>{}</dc:date>", esc(date));
        }
        // Its paragraphs on one line, as a note body's are: whitespace between them would be
        // text of the paragraph holding the comment.
        // An annotation holds paragraphs and lists only (rng:7787), so a table in a comment
        // gives up its grid and keeps its text, cell by cell.
        self.in_note = true;
        let mut body = String::new();
        self.blocks(&mut body, &flatten_tables(&comment.blocks), 0);
        self.in_note = false;
        if body.trim().is_empty() {
            body.push_str("<text:p/>");
        }
        for line in body.lines() {
            out.push_str(line.trim_start());
        }
        out.push_str("</office:annotation>");
    }

    fn image(&mut self, out: &mut String, image: &Image) {
        use base64::Engine as _;
        self.report.images += 1;
        let mut graphic = String::new();
        let mut offsets = String::new();
        let placed = image
            .place
            .as_ref()
            .and_then(|(across, down)| Some((odf_axis(across, true)?, odf_axis(down, false)?)));
        let anchor = match placed {
            Some((across, down)) => {
                let _ = write!(
                    graphic,
                    " style:wrap=\"run-through\" style:run-through=\"foreground\" style:horizontal-pos=\"{}\" style:horizontal-rel=\"{}\" style:vertical-pos=\"{}\" style:vertical-rel=\"{}\"",
                    across.1, across.0, down.1, down.0
                );
                for (name, offset) in [("x", across.2), ("y", down.2)] {
                    if let Some(offset) = offset {
                        let _ = write!(offsets, " svg:{name}=\"{}\"", props::emu(offset));
                    }
                }
                "paragraph"
            }
            None if image.inline => "as-char",
            None => "char",
        };
        if let Some(crop) = image.crop {
            match grind_text::picture::own_mm(&image.data) {
                Some((width, height)) => {
                    let mm = |thousandths: i64, of: f64| {
                        format!("{:.6}mm", thousandths as f64 / 100_000.0 * of)
                    };
                    let [top, right, bottom, left] = crop;
                    let _ = write!(
                        graphic,
                        " fo:clip=\"rect({}, {}, {}, {})\"",
                        mm(top, height),
                        mm(right, width),
                        mm(bottom, height),
                        mm(left, width)
                    );
                }
                None => self.report.drop_one(Dropped::PictureCrop),
            }
        }
        let _ = write!(out, "<draw:frame text:anchor-type=\"{anchor}\"");
        if !graphic.is_empty() {
            let next = self.graphic_styles.len() + 1;
            let name = self
                .graphic_styles
                .entry(graphic)
                .or_insert_with(|| format!("fr{next}"));
            let _ = write!(out, " draw:style-name=\"{name}\"{offsets}");
        }
        if let Some(width) = image.width.filter(|w| *w > 0) {
            let _ = write!(out, " svg:width=\"{}\"", props::emu(width));
        }
        if let Some(height) = image.height.filter(|h| *h > 0) {
            let _ = write!(out, " svg:height=\"{}\"", props::emu(height));
        }
        let _ = write!(
            out,
            "><draw:image draw:mime-type=\"{}\"><office:binary-data>{}</office:binary-data></draw:image></draw:frame>",
            esc(&image.mime),
            base64::engine::general_purpose::STANDARD.encode(&image.data)
        );
    }

    // ---- tables ----

    fn table(&mut self, out: &mut String, table: &Table, depth: usize) {
        // A table with no rows has nothing to show, and ODF requires one (rng:13942).
        if table.rows.is_empty() {
            return;
        }
        self.report.tables += 1;
        let n = self.report.tables;
        let name = format!("Table{n}");
        let style_id = table
            .style
            .clone()
            .filter(|id| self.styles().get(id).is_some())
            .or_else(|| self.styles().default_table.clone());
        let mut look = style_id
            .as_deref()
            .map_or_default(|id| self.styles().table_look(id));
        let base = style_id.as_deref().map_or_default(|id| {
            let resolved = styles::resolved(self.styles(), id);
            ParaProps {
                tabs: None,
                ..resolved
            }
        });
        let on = table.conditions.unwrap_or_default();
        let outer = std::mem::take(&mut self.table_layer);
        for (k, v) in &table.look.borders {
            look.borders.insert(k, v.clone());
        }
        for (k, v) in &table.look.margins {
            look.margins.insert(k, *v);
        }
        if table.look.fill.is_some() {
            look.fill.clone_from(&table.look.fill);
        }

        // The grid: Word's own column widths, or as many columns as the widest row asks for.
        let widest = table
            .rows
            .iter()
            .map(|row| {
                row.before as usize
                    + row.after as usize
                    + row.cells.iter().map(|c| c.span as usize).sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        let columns = table.grid.len().max(widest).max(1);

        // Table and column styles.
        let mut styles = String::new();
        let width: i64 = table.grid.iter().sum();
        let mut table_props = Props::default();
        if width > 0 {
            table_props.set("style:width", props::twips(width));
        }
        table_props.set(
            "table:align",
            match table.align {
                Some("center") => "center",
                Some("end") => "right",
                _ => "left",
            },
        );
        if table.page_break_before {
            table_props.set("fo:break-before", "page");
        }
        if let Some(number) = table.page_number {
            table_props.set("style:page-number", number.to_string());
        }
        table_props.set("table:border-model", "collapsing");
        let master = table
            .master_page
            .as_deref()
            .map_or_default(|m| format!(" style:master-page-name=\"{}\"", esc(m)));
        let _ = writeln!(
            styles,
            "  <style:style style:name=\"{name}\" style:family=\"table\"{master}><style:table-properties{}/></style:style>",
            table_props.attributes()
        );
        for (i, w) in table.grid.iter().enumerate() {
            // A column of no width is a column ODF cannot size (its lengths are positive); it
            // is declared with no width rather than an invalid one.
            let width = match *w {
                0 => String::new(),
                w => format!(" style:column-width=\"{}\"", props::twips(w)),
            };
            let _ = writeln!(
                styles,
                "  <style:style style:name=\"{name}.C{}\" style:family=\"table-column\"><style:table-column-properties{width}/></style:style>",
                i + 1
            );
        }
        self.tables.push(styles);

        // Where each cell sits, and how far down each vertical merge reaches.
        let positions: Vec<Vec<usize>> = table
            .rows
            .iter()
            .map(|row| {
                let mut at = row.before as usize;
                row.cells
                    .iter()
                    .map(|cell| {
                        let here = at;
                        at += cell.span as usize;
                        here
                    })
                    .collect()
            })
            .collect();
        let continues = |r: usize, column: usize| -> bool {
            table.rows.get(r).is_some_and(|row| {
                row.cells
                    .iter()
                    .zip(&positions[r])
                    .any(|(cell, at)| *at == column && cell.vmerge == VMerge::Continue)
            })
        };

        let _ = writeln!(
            out,
            "{}<table:table table:name=\"{name}\" table:style-name=\"{name}\">",
            pad(depth)
        );
        if table.grid.is_empty() {
            let _ = writeln!(
                out,
                "{}<table:table-column table:number-columns-repeated=\"{columns}\"/>",
                pad(depth + 1)
            );
        } else {
            for i in 0..table.grid.len() {
                let _ = writeln!(
                    out,
                    "{}<table:table-column table:style-name=\"{name}.C{}\"/>",
                    pad(depth + 1),
                    i + 1
                );
            }
            if columns > table.grid.len() {
                let _ = writeln!(
                    out,
                    "{}<table:table-column table:number-columns-repeated=\"{}\"/>",
                    pad(depth + 1),
                    columns - table.grid.len()
                );
            }
        }
        // Only the rows at the top can repeat on every page — `table:table-header-rows` is one
        // group at the start (rng:13931), as Word's own repeated rows are.
        let headers = table.rows.iter().take_while(|row| row.header).count();
        let rows = table.rows.len();
        for (r, row) in table.rows.iter().enumerate() {
            if r == 0 && headers > 0 {
                let _ = writeln!(out, "{}<table:table-header-rows>", pad(depth + 1));
            }
            let inner = depth + 1 + usize::from(r < headers);
            let mut row_props = Props::default();
            if let Some((height, exact)) = row.height {
                row_props.set(
                    if exact {
                        "style:row-height"
                    } else {
                        "style:min-row-height"
                    },
                    props::twips(height),
                );
            }
            if row.unsplit {
                row_props.set("fo:keep-together", "always");
            }
            let _ = write!(out, "{}<table:table-row", pad(inner));
            if !row_props.is_empty() {
                let style = self.row_style(row_props);
                let _ = write!(out, " table:style-name=\"{style}\"");
            }
            out.push_str(">\n");
            let mut at = 0usize;
            let empty_cell = |out: &mut String| {
                let _ = writeln!(
                    out,
                    "{}<table:table-cell office:value-type=\"string\"><text:p/></table:table-cell>",
                    pad(inner + 1)
                );
            };
            for _ in 0..row.before {
                empty_cell(out);
                at += 1;
            }
            for (cell, column) in row.cells.iter().zip(&positions[r]) {
                let column = *column;
                let span = cell.span as usize;
                at = column + span;
                if cell.vmerge == VMerge::Continue && r > 0 {
                    for _ in 0..span {
                        let _ = writeln!(out, "{}<table:covered-table-cell/>", pad(inner + 1));
                    }
                    continue;
                }
                let mut down = 1;
                if cell.vmerge == VMerge::Restart {
                    while continues(r + down, column) {
                        down += 1;
                    }
                }
                let at = Place {
                    top: r == 0,
                    bottom: r + down >= rows,
                    left: column == 0,
                    right: column + span >= columns,
                };
                let condition = conditions_at(&look, on, at, r, column);
                let cell_props = cell_look(cell, &look, &condition, at);
                self.table_layer = base.clone();
                self.table_layer.layer(&condition.props);
                let style = self.cell_style(cell_props);
                let _ = write!(
                    out,
                    "{}<table:table-cell table:style-name=\"{style}\" office:value-type=\"string\"",
                    pad(inner + 1)
                );
                if span > 1 {
                    let _ = write!(out, " table:number-columns-spanned=\"{span}\"");
                }
                if down > 1 {
                    let _ = write!(out, " table:number-rows-spanned=\"{down}\"");
                }
                out.push_str(">\n");
                if cell.blocks.is_empty() {
                    let _ = writeln!(out, "{}<text:p/>", pad(inner + 2));
                } else {
                    self.blocks(out, &cell.blocks, inner + 2);
                }
                let _ = writeln!(out, "{}</table:table-cell>", pad(inner + 1));
                for _ in 1..span {
                    let _ = writeln!(out, "{}<table:covered-table-cell/>", pad(inner + 1));
                }
            }
            while at < columns {
                empty_cell(out);
                at += 1;
            }
            let _ = writeln!(out, "{}</table:table-row>", pad(inner));
            if r + 1 == headers {
                let _ = writeln!(out, "{}</table:table-header-rows>", pad(depth + 1));
            }
        }
        let _ = writeln!(out, "{}</table:table>", pad(depth));
        self.table_layer = outer;
    }

    fn cell_style(&mut self, props: Props) -> String {
        let next = self.cell_styles.len() + 1;
        self.cell_styles
            .entry(props)
            .or_insert_with(|| format!("Cell{next}"))
            .clone()
    }

    fn row_style(&mut self, props: Props) -> String {
        let next = self.row_styles.len() + 1;
        self.row_styles
            .entry(props)
            .or_insert_with(|| format!("Row{next}"))
            .clone()
    }

    // ---- styles ----

    fn default_style(&self, out: &mut String) {
        let mut defaults = self.styles().defaults.clone();
        if let Some(tab) = self.input.default_tab.filter(|t| *t > 0) {
            defaults
                .para
                .set("style:tab-stop-distance", props::twips(tab));
        }
        let _ = writeln!(out, "  <style:default-style style:family=\"paragraph\">");
        write_props(out, &defaults, "   ", self.auto_spacing());
        out.push_str("  </style:default-style>\n");
    }

    fn named_styles(&self, out: &mut String) {
        let styles = self.styles();
        for id in &styles.order {
            let style = &styles.by_id[id];
            let family = match style.kind {
                Kind::Paragraph => "paragraph",
                Kind::Character => "text",
                _ => continue,
            };
            let Some(name) = styles.odf_name(id) else {
                continue;
            };
            let display = styles::display_name(style);
            let _ = write!(
                out,
                "  <style:style style:name=\"{}\" style:family=\"{family}\"",
                esc(name)
            );
            if display != name {
                let _ = write!(out, " style:display-name=\"{}\"", esc(&display));
            }
            if let Some(parent) = style
                .based_on
                .as_deref()
                .filter(|p| styles.get(p).is_some_and(|p| p.kind == style.kind))
                .and_then(|p| styles.odf_name(p))
            {
                let _ = write!(out, " style:parent-style-name=\"{}\"", esc(parent));
            }
            if let Some(next) = style
                .next
                .as_deref()
                .filter(|_| style.kind == Kind::Paragraph)
                .and_then(|n| styles.odf_name(n))
            {
                let _ = write!(out, " style:next-style-name=\"{}\"", esc(next));
            }
            if style.kind == Kind::Paragraph
                && let Some(level) = styles.outline(id)
            {
                let _ = write!(out, " style:default-outline-level=\"{}\"", level + 1);
            }
            let mut props = style.props.clone();
            if style.kind == Kind::Paragraph {
                let mut under = self.styles().defaults.clone();
                if let Some(parent) = style
                    .based_on
                    .as_deref()
                    .filter(|p| styles.get(p).is_some_and(|p| p.kind == style.kind))
                {
                    under.layer(&styles::resolved(styles, parent));
                }
                complete_spacing(&mut props.para, &under.para);
            }
            if style.kind == Kind::Character {
                props.para = Props::default();
                props.tabs = None;
            } else {
                let parent = style
                    .based_on
                    .as_deref()
                    .filter(|p| styles.get(p).is_some_and(|p| p.kind == style.kind));
                let own = ParaProps {
                    tabs: style.props.tabs.clone(),
                    ..ParaProps::default()
                };
                props.tabs = self.tab_stops(parent, Some(id), &own);
            }
            if props.is_empty() {
                out.push_str("/>\n");
            } else {
                out.push_str(">\n");
                write_props(out, &props, "   ", self.auto_spacing());
                out.push_str("  </style:style>\n");
            }
        }
    }

    fn page_layout(out: &mut String, s: &Section, page: &Page, number: usize) {
        // Word's own default page when a document states none: US Letter, one-inch margins
        // (§17.6.13's and §17.6.11's absent-element behaviour is Word's application default —
        // `doc/docx-format.md` §5.1).
        let width = s.width.unwrap_or(12_240);
        let height = s.height.unwrap_or(15_840);
        let top = s.top.unwrap_or(1440).abs();
        let bottom = s.bottom.unwrap_or(1440).abs();
        let left = s.left.unwrap_or(1440) + s.gutter.unwrap_or(0);
        let right = s.right.unwrap_or(1440);
        let has_header =
            page.header.is_some() || page.header_first.is_some() || page.header_even.is_some();
        let has_footer =
            page.footer.is_some() || page.footer_first.is_some() || page.footer_even.is_some();
        // With a header, ODF's page margin runs to the *header*, and the header's own height
        // takes up the rest of the way to the body — Word's `w:header` is that first distance
        // and `w:top` the whole of it (`doc/docx-format.md` §5.2).
        let header_at = s.header.unwrap_or(720).clamp(0, top);
        let footer_at = s.footer.unwrap_or(720).clamp(0, bottom);
        let mut p = Props::default();
        p.set("fo:page-width", props::twips(width));
        p.set("fo:page-height", props::twips(height));
        p.set(
            "style:print-orientation",
            if s.landscape { "landscape" } else { "portrait" },
        );
        // A page border stands in the margin, `w:space` from the paper or from the text's edge
        // — the header's or footer's where there is one — and ODF's margin runs to the border,
        // its padding from there to that edge (`doc/docx-format.md` §5.5).
        let edges = [
            if has_header { header_at } else { top },
            right,
            if has_footer { footer_at } else { bottom },
            left,
        ];
        let sides = [
            ("fo:margin-top", "fo:border-top", "fo:padding-top"),
            ("fo:margin-right", "fo:border-right", "fo:padding-right"),
            ("fo:margin-bottom", "fo:border-bottom", "fo:padding-bottom"),
            ("fo:margin-left", "fo:border-left", "fo:padding-left"),
        ];
        for ((edge, (margin_at, border_at, padding_at)), border) in
            edges.into_iter().zip(sides).zip(&s.borders)
        {
            let edge = edge as f64 / 20.0;
            let Some(border) = border else {
                p.set(margin_at, props::pt(edge));
                continue;
            };
            let (margin, padding) = if s.borders_from_page {
                (border.space, edge - border.space - border.width)
            } else {
                (edge - border.space - border.width, border.space)
            };
            p.set(margin_at, props::pt(margin.max(0.0)));
            p.set(border_at, border.line.clone());
            p.set(padding_at, props::pt(padding.max(0.0)));
        }
        if s.page_format.is_some() {
            p.set("style:num-format", s.page_numbers());
        }
        let _ = writeln!(
            out,
            "  <style:page-layout style:name=\"pm{number}\"><style:page-layout-properties{}/>",
            p.attributes()
        );
        if has_header {
            let _ = writeln!(
                out,
                "   <style:header-style><style:header-footer-properties fo:min-height=\"{}\" fo:margin-bottom=\"0pt\"/></style:header-style>",
                props::twips(top - header_at)
            );
        }
        if has_footer {
            let _ = writeln!(
                out,
                "   <style:footer-style><style:header-footer-properties fo:min-height=\"{}\" fo:margin-top=\"0pt\"/></style:footer-style>",
                props::twips(bottom - footer_at)
            );
        }
        out.push_str("  </style:page-layout>\n");
    }

    fn automatic_styles(&mut self, out: &mut String) {
        for ((parent, props, master), name) in by_name(&self.paragraph_styles) {
            let _ = write!(
                out,
                "  <style:style style:name=\"{name}\" style:family=\"paragraph\""
            );
            if let Some(parent) = parent {
                let _ = write!(out, " style:parent-style-name=\"{}\"", esc(parent));
            }
            if let Some(master) = master {
                let _ = write!(out, " style:master-page-name=\"{}\"", esc(master));
            }
            out.push_str(">\n");
            write_props(out, props, "   ", self.auto_spacing());
            out.push_str("  </style:style>\n");
        }
        for ((parent, props), name) in by_name(&self.text_styles) {
            let _ = write!(
                out,
                "  <style:style style:name=\"{name}\" style:family=\"text\""
            );
            if let Some(parent) = parent {
                let _ = write!(out, " style:parent-style-name=\"{}\"", esc(parent));
            }
            let _ = writeln!(
                out,
                "><style:text-properties{}/></style:style>",
                props.attributes()
            );
        }
        for (num, name) in self.list_styles.clone() {
            self.list_style_definition(out, num, &name);
        }
        for styles in &self.tables {
            out.push_str(styles);
        }
        for (props, name) in by_name(&self.cell_styles) {
            let _ = writeln!(
                out,
                "  <style:style style:name=\"{name}\" style:family=\"table-cell\"><style:table-cell-properties{}/></style:style>",
                props.attributes()
            );
        }
        for (props, name) in by_name(&self.row_styles) {
            let _ = writeln!(
                out,
                "  <style:style style:name=\"{name}\" style:family=\"table-row\"><style:table-row-properties{}/></style:style>",
                props.attributes()
            );
        }
        for (attributes, name) in by_name(&self.graphic_styles) {
            let _ = writeln!(
                out,
                "  <style:style style:name=\"{name}\" style:family=\"graphic\"><style:graphic-properties{attributes}/></style:style>"
            );
        }
    }

    /// A named character style for each numbered level of the lists written that states run
    /// properties, which its labels are set in.
    fn label_styles(&mut self, out: &mut String) {
        let lists = self
            .outline_list
            .into_iter()
            .chain(self.list_styles.keys().copied());
        for num in lists {
            let Some(list) = self.input.numbering.lists.get(&num) else {
                continue;
            };
            for (i, level) in list.levels.iter().enumerate() {
                if level.format == "bullet"
                    || level.props.is_empty()
                    || self.label_styles.contains_key(&(num, i))
                {
                    continue;
                }
                let k = self.label_styles.len() + 1;
                let name = format!("ListLabel_20_{k}");
                let _ = writeln!(
                    out,
                    "  <style:style style:name=\"{name}\" style:display-name=\"ListLabel {k}\" style:family=\"text\"><style:text-properties{}/></style:style>",
                    level.props.attributes()
                );
                self.label_styles.insert((num, i), name);
            }
        }
    }

    /// ` text:style-name="…"` for the label of `num`'s level `i`, where it has a style.
    fn label_style(&self, num: i64, i: usize) -> String {
        self.label_styles
            .get(&(num, i))
            .map_or_default(|name| format!(" text:style-name=\"{name}\""))
    }

    /// `text:outline-style` from the list that numbers the headings — nothing when none does.
    fn outline_style(&self, out: &mut String) {
        let Some((num, list)) = self
            .outline_list
            .and_then(|n| Some((n, self.input.numbering.lists.get(&n)?)))
        else {
            return;
        };
        out.push_str("  <text:outline-style style:name=\"Outline\">\n");
        for (i, level) in list.levels.iter().enumerate() {
            let n = i + 1;
            let (prefix, suffix, shown) = numbering::label_parts(&level.text);
            let format = if level.format == "bullet" || level.text.is_empty() {
                ""
            } else {
                numbering::num_format(&level.format)
            };
            let mut attributes = format!(" style:num-format=\"{format}\"");
            if !format.is_empty() {
                attributes.push_str(&self.label_style(num, i));
                if !prefix.is_empty() {
                    let _ = write!(attributes, " style:num-prefix=\"{}\"", esc(&prefix));
                }
                if !suffix.is_empty() {
                    let _ = write!(attributes, " style:num-suffix=\"{}\"", esc(&suffix));
                }
                if shown > 1 {
                    let _ = write!(attributes, " text:display-levels=\"{}\"", shown.min(n));
                }
                if level.start != 1 {
                    let _ = write!(attributes, " text:start-value=\"{}\"", level.start.max(0));
                }
            }
            let _ = if self.outline_levels.contains(&(i as i64)) {
                writeln!(
                    out,
                    "   <text:outline-level-style text:level=\"{n}\"{attributes}>{}</text:outline-level-style>",
                    label_position(level, n)
                )
            } else {
                writeln!(
                    out,
                    "   <text:outline-level-style text:level=\"{n}\"{attributes}/>"
                )
            };
        }
        out.push_str("  </text:outline-style>\n");
    }

    fn list_style_definition(&self, out: &mut String, num: i64, name: &str) {
        let Some(list) = self.input.numbering.lists.get(&num) else {
            return;
        };
        let _ = writeln!(out, "  <text:list-style style:name=\"{name}\">");
        for (i, level) in list.levels.iter().enumerate() {
            let n = i + 1;
            let position = label_position(level, n);
            if level.format == "bullet" {
                let bullet = numbering::bullet(&level.text, level.props.get("fo:font-family"));
                let _ = writeln!(
                    out,
                    "   <text:list-level-style-bullet text:level=\"{n}\" text:bullet-char=\"{}\">{position}</text:list-level-style-bullet>",
                    esc(&bullet.to_string())
                );
            } else {
                let (prefix, suffix, shown) = numbering::label_parts(&level.text);
                let mut attributes = format!(
                    " style:num-format=\"{}\"{}",
                    numbering::num_format(&level.format),
                    self.label_style(num, i)
                );
                if !prefix.is_empty() {
                    let _ = write!(attributes, " style:num-prefix=\"{}\"", esc(&prefix));
                }
                if !suffix.is_empty() {
                    let _ = write!(attributes, " style:num-suffix=\"{}\"", esc(&suffix));
                }
                if shown > 1 {
                    let _ = write!(attributes, " text:display-levels=\"{}\"", shown.min(n));
                }
                if level.start != 1 {
                    let _ = write!(attributes, " text:start-value=\"{}\"", level.start.max(0));
                }
                let _ = writeln!(
                    out,
                    "   <text:list-level-style-number text:level=\"{n}\"{attributes}>{position}</text:list-level-style-number>"
                );
            }
        }
        out.push_str("  </text:list-style>\n");
    }
}

/// Word inherits the space above and below one by one, and ODF's readers take them with
/// contextual spacing as one unit (`doc/odt-format.md` §5c fact 31): where `props` states part of
/// it, the rest is what `under` — everything it would inherit — says.
fn complete_spacing(props: &mut Props, under: &Props) {
    const UNIT: [&str; 3] = [
        "fo:margin-top",
        "fo:margin-bottom",
        "style:contextual-spacing",
    ];
    if !UNIT.iter().any(|key| props.get(key).is_some()) {
        return;
    }
    for key in UNIT {
        if props.get(key).is_none()
            && let Some(value) = under.get(key)
        {
            props.set(key, value);
        }
    }
}

/// Whether the default paragraph style's `stated` value of `key` gives way to a table
/// style's: 11 or 12 points, and left alignment ([MS-DOCX] §2.3.1, `doc/docx-format.md` §6.7).
fn yields_to_table_style(key: &str, stated: &str) -> bool {
    match key {
        "fo:font-size" | "style:font-size-asian" | "style:font-size-complex" => {
            matches!(stated, "11pt" | "12pt")
        }
        "fo:text-align" => matches!(stated, "start" | "left"),
        _ => false,
    }
}

/// Where level `n`'s label and text go: Word's indent and hanging indent. The text follows the
/// label at a tab with no stop of the level's own, which takes it to the paragraph's indent — a
/// paragraph's `w:ind` moves the text with it, as Word's hanging indent does (`doc/docx-format.md`
/// §4).
fn label_position(level: &numbering::Level, n: usize) -> String {
    let left = level.left.unwrap_or(720 * n as i64);
    let hanging = level.hanging.unwrap_or(360);
    format!(
        "<style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" fo:text-indent=\"{}\" fo:margin-left=\"{}\"/></style:list-level-properties>",
        props::twips(-hanging),
        props::twips(left)
    )
}

/// Close lists until only `keep` remain open.
fn close_lists(out: &mut String, open: &mut Vec<i64>, keep: usize, depth: usize) {
    while open.len() > keep {
        let level = open.len();
        let at = depth + 2 * (level - 1);
        let _ = writeln!(out, "{}</text:list-item>", pad(at + 1));
        let _ = writeln!(out, "{}</text:list>", pad(at));
        open.pop();
    }
}

/// A pool's entries in the order their names were handed out — `P1`, `P2`, … — so the styles
/// are written in a stable order that reads like the document.
/// Whether ODF can say where a Word picture the text runs through goes (`doc/docx-format.md`
/// §7.2).
pub(crate) fn placeable(across: &Axis, down: &Axis) -> bool {
    odf_axis(across, true).is_some() && odf_axis(down, false).is_some()
}

/// A Word axis as ODF's `-rel` and `-pos`, and the offset in EMU for `from-left`/`from-top`.
fn odf_axis(axis: &Axis, across: bool) -> Option<(&'static str, &'static str, Option<i64>)> {
    let rel = match (axis.from.as_str(), across) {
        ("page", _) => "page",
        ("margin" | "column", true) | ("paragraph", false) => "paragraph",
        ("margin", false) => "page-content",
        _ => return None,
    };
    let (pos, offset) = match (&axis.at, across) {
        (At::Offset(emu), true) => ("from-left", Some(*emu)),
        (At::Offset(emu), false) => ("from-top", Some(*emu)),
        (At::Align(align), true) => match align.as_str() {
            "left" => ("left", None),
            "center" => ("center", None),
            "right" => ("right", None),
            _ => return None,
        },
        // A paragraph has no height to align in until it is set.
        (At::Align(_), false) if rel == "paragraph" => return None,
        (At::Align(align), false) => match align.as_str() {
            "top" => ("top", None),
            "center" => ("middle", None),
            "bottom" => ("bottom", None),
            _ => return None,
        },
    };
    Some((rel, pos, offset))
}

fn by_name<K>(pool: &BTreeMap<K, String>) -> Vec<(&K, &String)> {
    let mut entries: Vec<_> = pool.iter().collect();
    entries.sort_by_key(|(_, name)| {
        let digits: String = name.chars().filter(char::is_ascii_digit).collect();
        digits.parse::<usize>().unwrap_or(0)
    });
    entries
}

/// A paragraph style's properties: `style:paragraph-properties` with its tab stops, then
/// `style:text-properties`; autospacing is `auto`'s length.
fn write_props(out: &mut String, props: &ParaProps, indent: &str, auto: &str) {
    if !props.para.is_empty() || props.tabs.is_some() {
        let mut para = props.para.clone();
        for value in para.0.values_mut() {
            if value == props::AUTO_SPACING {
                auto.clone_into(value);
            }
        }
        let _ = write!(
            out,
            "{indent}<style:paragraph-properties{}",
            para.attributes()
        );
        match &props.tabs {
            Some(tabs) if tabs.is_empty() => {
                out.push_str("><style:tab-stops/></style:paragraph-properties>\n");
            }
            Some(tabs) => {
                out.push_str("><style:tab-stops>");
                for tab in tabs {
                    let _ = write!(
                        out,
                        "<style:tab-stop style:position=\"{}\" style:type=\"{}\"",
                        props::twips(tab.position),
                        tab.kind
                    );
                    if tab.kind == "char" {
                        out.push_str(" style:char=\".\"");
                    }
                    if let Some(leader) = tab.leader {
                        let _ = write!(
                            out,
                            " style:leader-style=\"solid\" style:leader-text=\"{}\"",
                            esc(&leader.to_string())
                        );
                    }
                    out.push_str("/>");
                }
                out.push_str("</style:tab-stops></style:paragraph-properties>\n");
            }
            _ => out.push_str("/>\n"),
        }
    }
    if !props.text.is_empty() {
        let _ = writeln!(
            out,
            "{indent}<style:text-properties{}/>",
            props.text.attributes()
        );
    }
}

/// Tab stops measured from the page margin, re-measured from an indent of `indent` twips.
fn shift_tabs(tabs: &[Tab], indent: i64) -> Vec<Tab> {
    tabs.iter()
        .filter(|t| !t.clear)
        .map(|t| Tab {
            position: t.position - indent,
            ..t.clone()
        })
        .filter(|t| t.position >= 0)
        .collect()
}

/// `36pt` → `36.0`.
fn points(length: &str) -> Option<f64> {
    length.trim().strip_suffix("pt")?.trim().parse().ok()
}

/// Where a cell is in its table: on which of its edges.
#[derive(Clone, Copy, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per edge of the table"
)]
struct Place {
    top: bool,
    bottom: bool,
    left: bool,
    right: bool,
}

/// What its table style's conditions give the cell at row `r` and column `column`, laid over
/// each other in Word's order (`doc/docx-format.md` §6.6), its borders resolved to its own four
/// sides.
fn conditions_at(
    look: &styles::TableLook,
    on: crate::body::Conditions,
    at: Place,
    r: usize,
    column: usize,
) -> styles::CellLook {
    /// The part of the table a condition picks out, which says which of a cell's sides are
    /// that part's edges rather than lines inside it.
    #[derive(Clone, Copy)]
    enum Part {
        Row,
        Column,
        Cell,
    }
    let first_row = on.first_row && at.top;
    let last_row = on.last_row && at.bottom;
    let first_column = on.first_column && at.left;
    let last_column = on.last_column && at.right;
    // A band size of 0 shows no column bands; for rows Word's answer is not known, and it is
    // read as unstated.
    let band =
        |index: usize, skip: bool, size: Option<i64>, odd: &'static str, even: &'static str| {
            let index = index.checked_sub(usize::from(skip))?;
            let size = usize::try_from(size.unwrap_or(1)).ok().filter(|n| *n > 0)?;
            Some(if (index / size).is_multiple_of(2) {
                odd
            } else {
                even
            })
        };
    let row_band_size = look.row_band.filter(|n| *n > 0);
    let row_band = (on.row_bands && !first_row && !last_row)
        .then(|| band(r, on.first_row, row_band_size, "band1Horz", "band2Horz"))
        .flatten();
    let column_band = (on.column_bands && !first_column && !last_column)
        .then(|| {
            band(
                column,
                on.first_column,
                look.column_band,
                "band1Vert",
                "band2Vert",
            )
        })
        .flatten();
    let parts = [
        row_band.map(|kind| (kind, Part::Row)),
        column_band.map(|kind| (kind, Part::Column)),
        first_column.then_some(("firstCol", Part::Column)),
        last_column.then_some(("lastCol", Part::Column)),
        first_row.then_some(("firstRow", Part::Row)),
        last_row.then_some(("lastRow", Part::Row)),
        (first_row && first_column).then_some(("nwCell", Part::Cell)),
        (first_row && last_column).then_some(("neCell", Part::Cell)),
        (last_row && first_column).then_some(("swCell", Part::Cell)),
        (last_row && last_column).then_some(("seCell", Part::Cell)),
    ];
    let mut out = styles::CellLook::default();
    for (kind, part) in parts.into_iter().flatten() {
        let Some(condition) = look.conditions.get(kind) else {
            continue;
        };
        out.props.layer(&condition.props);
        if condition.fill.is_some() {
            out.fill.clone_from(&condition.fill);
        }
        let (across, down) = match part {
            Part::Row => (false, true),
            Part::Column => (true, false),
            Part::Cell => (true, true),
        };
        for (side, edge, outer, inner) in [
            ("top", down || at.top, "top", "insideH"),
            ("bottom", down || at.bottom, "bottom", "insideH"),
            ("left", across || at.left, "left", "insideV"),
            ("right", across || at.right, "right", "insideV"),
        ] {
            if let Some(line) = condition.borders.get(if edge { outer } else { inner }) {
                out.borders.insert(side, line.clone());
            }
        }
    }
    // A condition's vertical alignment is its rows', whatever part it picks out: a first
    // column's aligns every row, a corner's its row.
    let whole_rows = [
        (on.row_bands && !first_row && !last_row)
            .then(|| band(r, on.first_row, row_band_size, "band1Horz", "band2Horz"))
            .flatten(),
        on.column_bands.then_some("band1Vert"),
        on.column_bands.then_some("band2Vert"),
        on.first_column.then_some("firstCol"),
        on.last_column.then_some("lastCol"),
        first_row.then_some("firstRow"),
        last_row.then_some("lastRow"),
        (first_row && on.first_column).then_some("nwCell"),
        (first_row && on.last_column).then_some("neCell"),
        (last_row && on.first_column).then_some("swCell"),
        (last_row && on.last_column).then_some("seCell"),
    ];
    for kind in whole_rows.into_iter().flatten() {
        if let Some(valign) = look.conditions.get(kind).and_then(|c| c.valign) {
            out.valign = Some(valign);
        }
    }
    out
}

/// A cell's look: its own borders, fill, alignment and margins over its table style's
/// conditions, over the table's.
fn cell_look(
    cell: &crate::body::Cell,
    table: &styles::TableLook,
    condition: &styles::CellLook,
    at: Place,
) -> Props {
    let mut p = Props::default();
    let side = |own: &str, edge: bool, outer: &str, inner: &str| -> Option<String> {
        match cell
            .look
            .borders
            .get(own)
            .or_else(|| condition.borders.get(own))
        {
            Some(line) => line.clone(),
            None => table
                .borders
                .get(if edge { outer } else { inner })
                .cloned()
                .flatten(),
        }
    };
    for (key, line) in [
        ("fo:border-top", side("top", at.top, "top", "insideH")),
        (
            "fo:border-bottom",
            side("bottom", at.bottom, "bottom", "insideH"),
        ),
        ("fo:border-left", side("left", at.left, "left", "insideV")),
        (
            "fo:border-right",
            side("right", at.right, "right", "insideV"),
        ),
    ] {
        p.set(key, line.unwrap_or_else(|| "none".into()));
    }
    if let Some(fill) = [&cell.look.fill, &condition.fill, &table.fill]
        .into_iter()
        .find_map(Clone::clone)
    {
        p.set("fo:background-color", fill);
    }
    if let Some(valign) = cell.look.valign.or(condition.valign) {
        p.set("style:vertical-align", valign);
    }
    // Word's cell margins: the cell's own, then the table's, then what is assumed — 108 twips
    // left and right, nothing above and below, measured on the oracle (`doc/docx-format.md`
    // §6.2).
    for (side, key, fallback) in [
        ("top", "fo:padding-top", 0),
        ("bottom", "fo:padding-bottom", 0),
        ("left", "fo:padding-left", 108),
        ("right", "fo:padding-right", 108),
    ] {
        let twips = cell
            .margins
            .get(side)
            .or_else(|| table.margins.get(side))
            .copied()
            .unwrap_or(fallback);
        p.set(key, props::twips(twips.max(0)));
    }
    p
}

/// Text, with every piece of significant whitespace as the element ODF has for it — `text:s`
/// for a space XML would collapse, `text:tab`, `text:line-break` (`doc/odt-format.md` §3.3).
fn encode(out: &mut String, text: &str, space: &mut bool) {
    let mut run = 0usize;
    let flush = |out: &mut String, run: &mut usize| {
        match *run {
            0 => {}
            1 => out.push_str("<text:s/>"),
            n => {
                let _ = write!(out, "<text:s text:c=\"{n}\"/>");
            }
        }
        *run = 0;
    };
    for c in text.chars() {
        match c {
            ' ' if *space => run += 1,
            ' ' => {
                out.push(' ');
                *space = true;
            }
            '\t' => {
                flush(out, &mut run);
                out.push_str("<text:tab/>");
                *space = false;
            }
            '\n' | '\r' => {
                flush(out, &mut run);
                out.push_str("<text:line-break/>");
                *space = true;
            }
            // Characters XML 1.0 cannot carry at all — a control character a producer let
            // through — are dropped rather than making the whole document unreadable.
            '\0'..='\x1f' => {}
            c => {
                flush(out, &mut run);
                out.push_str(&esc(&c.to_string()));
                *space = false;
            }
        }
    }
    flush(out, &mut run);
}

/// Drop the space Word puts between a note's own number and its text: ODF draws the citation
/// apart from the body, and a leading space there would be an indent.
fn trim_leading_space(blocks: &mut [Block]) {
    if let Some(Block::Para(first)) = blocks.first_mut()
        && let Some(Inline::Text(text, _)) = first.inlines.iter_mut().find(|i| !i.is_mark())
    {
        *text = text.trim_start().to_owned();
    }
}

/// Blocks with every table replaced by its cells' blocks, in reading order.
fn flatten_tables(blocks: &[Block]) -> Vec<Block> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Para(_) => out.push(block.clone()),
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        out.extend(flatten_tables(&cell.blocks));
                    }
                }
            }
        }
    }
    out
}

/// A comment's range name: the id, made an `NCName`.
fn comment_name(id: &str) -> String {
    format!(
        "comment{}",
        id.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
    )
}

/// Whether `date` is an `xsd:dateTime` as Word writes one — `2013-11-05T12:43:00Z` — which is
/// what `dc:date` must be; anything else is left out rather than written invalid.
fn is_date_time(date: &str) -> bool {
    let b = date.as_bytes();
    b.len() >= 19
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18]
            .iter()
            .all(|&i| b[i].is_ascii_digit())
}

/// `n` in a `w:numFmt`: Roman numerals in either case, anything else in decimal (§2.5).
fn count(n: usize, format: &str) -> String {
    match format {
        "lowerRoman" => roman(n),
        "upperRoman" => roman(n).to_uppercase(),
        _ => n.to_string(),
    }
}

/// Lower-case roman numerals — Word's default endnote numbering.
fn roman(mut n: usize) -> String {
    const TABLE: [(usize, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, numeral) in TABLE {
        while n >= value {
            out.push_str(numeral);
            n -= value;
        }
    }
    out
}

/// Which marginal a section reference names, for `lib.rs`.
#[must_use]
pub fn pick(refs: &[(Which, String)], which: Which) -> Option<&str> {
    refs.iter()
        .find(|(w, _)| *w == which)
        .map(|(_, id)| id.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_is_written_as_odf_elements() {
        let mut out = String::new();
        let mut space = true;
        encode(&mut out, " a  b\tc", &mut space);
        assert_eq!(out, "<text:s/>a <text:s/>b<text:tab/>c");
        let mut out = String::new();
        let mut space = false;
        encode(&mut out, "x   ", &mut space);
        assert_eq!(out, "x <text:s text:c=\"2\"/>");
    }

    #[test]
    fn a_date_is_written_only_when_it_is_a_date_and_time() {
        assert!(is_date_time("2013-11-05T12:43:00Z"));
        assert!(is_date_time("2013-11-05T12:43:00"));
        for not in [
            "2013-11-05",
            "2013-11-05 12:43:00",
            "2013/11-05T12:43:00",
            "2013-11/05T12:43:00",
            "2013-11-05T12-43:00",
            "2013-11-05T12:43-00",
            "2013-11-0xT12:43:00",
            "x013-11-05T12:43:00",
        ] {
            assert!(!is_date_time(not), "{not}");
        }
    }

    #[test]
    fn a_word_axis_in_odf_terms() {
        let axis = |from: &str, at: At| Axis {
            from: from.into(),
            at,
        };
        let align = |a: &str| At::Align(a.into());
        let across = [
            (
                axis("margin", align("left")),
                Some(("paragraph", "left", None)),
            ),
            (
                axis("column", align("center")),
                Some(("paragraph", "center", None)),
            ),
            (axis("page", align("right")), Some(("page", "right", None))),
            (
                axis("margin", At::Offset(7)),
                Some(("paragraph", "from-left", Some(7))),
            ),
            (axis("margin", align("inside")), None),
            (axis("character", At::Offset(7)), None),
            (axis("paragraph", At::Offset(7)), None),
        ];
        for (axis, odf) in across {
            assert_eq!(odf_axis(&axis, true), odf, "{axis:?}");
        }
        let down = [
            (
                axis("margin", align("top")),
                Some(("page-content", "top", None)),
            ),
            (
                axis("page", align("center")),
                Some(("page", "middle", None)),
            ),
            (
                axis("page", align("bottom")),
                Some(("page", "bottom", None)),
            ),
            (
                axis("paragraph", At::Offset(7)),
                Some(("paragraph", "from-top", Some(7))),
            ),
            (axis("paragraph", align("top")), None),
            (axis("page", align("inside")), None),
            (axis("line", At::Offset(7)), None),
            (axis("column", At::Offset(7)), None),
        ];
        for (axis, odf) in down {
            assert_eq!(odf_axis(&axis, false), odf, "{axis:?}");
        }
        let good = axis("page", At::Offset(0));
        let bad = axis("character", At::Offset(0));
        assert!(placeable(&good, &good));
        assert!(!placeable(&bad, &good));
        assert!(!placeable(&good, &bad));
    }

    #[test]
    fn a_control_character_is_dropped() {
        let mut out = String::new();
        encode(&mut out, "a\u{1}b\u{1f}c", &mut false);
        assert_eq!(out, "abc");
    }

    #[test]
    fn roman_numerals() {
        assert_eq!(count(14, "upperRoman"), "XIV");
        assert_eq!(count(14, "lowerRoman"), "xiv");
        assert_eq!(count(14, "decimal"), "14");
        assert_eq!(roman(1), "i");
        assert_eq!(roman(4), "iv");
        assert_eq!(roman(14), "xiv");
    }

    #[test]
    fn tabs_move_to_the_indent() {
        let tabs = [Tab {
            position: 2880,
            kind: "left",
            leader: None,
            clear: false,
        }];
        assert_eq!(shift_tabs(&tabs, 720)[0].position, 2160);
        assert!(
            shift_tabs(&tabs, 3000).is_empty(),
            "a stop behind the indent is gone"
        );
    }
}
