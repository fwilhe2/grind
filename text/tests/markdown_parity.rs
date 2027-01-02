// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What of a text document survives Markdown, as one list ([`rows`]): every kind of block, run and
//! formatting the model has, written in ODF, with the Markdown it becomes and what comes back from
//! that. Held both ways, so a construct that starts to survive has to be moved as well as one that
//! stops; `doc/markdown.md` §5 says the same in words.
//!
//! The model is taken apart field by field and variant by variant ([`Facts`], [`variants!`]), so a
//! new one does not compile until it has a name, and the list fails until it has a row.

use std::collections::BTreeSet;

use grind_text::model::{Block, BlockKind, Cell, Document, Run};
use grind_text::{App, CharStyle, Form, commonmark, odf};

/// What ODF → Markdown → ODF makes of a construct, in the [`Facts`] of the two documents.
enum Back {
    Kept,
    /// Gone, and nothing in its place.
    Dropped(&'static [&'static str]),
    /// The first gone, the second there instead.
    Changed(&'static [&'static str], &'static [&'static str]),
}
use Back::{Changed, Dropped, Kept};

struct Row {
    name: &'static str,
    /// The attributes of the text style `T`.
    look: &'static str,
    /// What is in `office:text`. `PIC` is a picture's base64.
    odt: &'static str,
    /// The Markdown written for it. `PIC` is the picture's file.
    markdown: &'static str,
    back: Back,
}

fn row(name: &'static str, odt: &'static str, markdown: &'static str, back: Back) -> Row {
    Row {
        name,
        look: "",
        odt,
        markdown,
        back,
    }
}

/// A word in the middle of a sentence with the formatting `look`.
fn look(name: &'static str, look: &'static str, markdown: &'static str, back: Back) -> Row {
    Row {
        look,
        ..row(
            name,
            r#"<text:p>a <text:span text:style-name="T">word</text:span> here</text:p>"#,
            markdown,
            back,
        )
    }
}

const PLAIN: &str = "a word here\n";

fn rows() -> Vec<Row> {
    [
        paragraphs(),
        lists_and_tables(),
        formatting(),
        inside_a_line(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn paragraphs() -> Vec<Row> {
    vec![
        row(
            "paragraphs",
            "<text:p>One.</text:p><text:p>Two.</text:p>",
            "One.\n\nTwo.\n",
            Kept,
        ),
        row(
            "an empty paragraph",
            "<text:p>One.</text:p><text:p/><text:p>Two.</text:p>",
            "One.\n\nTwo.\n",
            Dropped(&["paragraph"]),
        ),
        row(
            "headings",
            r#"<text:h text:outline-level="1">One</text:h><text:h text:outline-level="6">Six</text:h>"#,
            "# One\n\n###### Six\n",
            Kept,
        ),
        row(
            "a heading deeper than six",
            r#"<text:h text:outline-level="8">Eight</text:h>"#,
            "###### Eight\n",
            Changed(&["heading 8"], &["heading 6"]),
        ),
        row(
            "a paragraph style",
            r#"<text:p text:style-name="Title">A title</text:p>"#,
            "A title\n",
            Dropped(&["paragraph style Title"]),
        ),
        row(
            "code",
            r#"<text:p text:style-name="Preformatted_20_Text">let a = 1;</text:p><text:p text:style-name="Preformatted_20_Text"/><text:p text:style-name="Preformatted_20_Text"><text:s text:c="2"/>let b;</text:p>"#,
            "```\nlet a = 1;\n\n  let b;\n```\n",
            Kept,
        ),
        row(
            "a page break",
            r#"<text:p>One.</text:p><text:p text:style-name="Break">Two.</text:p>"#,
            "One.\n\nTwo.\n",
            Dropped(&["paragraph style Break", "page break"]),
        ),
        row(
            "a section",
            r#"<text:section text:name="S"><text:p>Inside.</text:p></text:section><text:p>After.</text:p>"#,
            "Inside.\n\nAfter.\n",
            Dropped(&["section 0"]),
        ),
        row(
            "a table of contents",
            r#"<text:table-of-content text:name="T"><text:table-of-content-source text:outline-level="1"/><text:index-body><text:p>One 1</text:p></text:index-body></text:table-of-content><text:h text:outline-level="1">One</text:h>"#,
            "# One\n",
            Dropped(&["paragraph", "generated", "text One 1"]),
        ),
    ]
}

fn lists_and_tables() -> Vec<Row> {
    vec![
        row(
            "a bulleted list",
            r#"<text:list text:style-name="Bullets"><text:list-item><text:p>a</text:p><text:list><text:list-item><text:p>b</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>c</text:p></text:list-item></text:list>"#,
            "- a\n  - b\n- c\n",
            Kept,
        ),
        row(
            "a numbered list",
            r#"<text:list text:style-name="Numbers"><text:list-item><text:p>a</text:p><text:list><text:list-item><text:p>b</text:p></text:list-item><text:list-item><text:p>c</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>d</text:p></text:list-item></text:list>"#,
            "1. a\n   1. b\n   2. c\n2. d\n",
            Kept,
        ),
        row(
            "bullets inside numbers",
            r#"<text:list text:style-name="Numbers"><text:list-item><text:p>a</text:p><text:list text:style-name="Bullets"><text:list-item><text:p>b</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>c</text:p></text:list-item></text:list>"#,
            "1. a\n   - b\n2. c\n",
            Kept,
        ),
        row(
            "a list starting at five",
            r#"<text:list text:style-name="Numbers"><text:list-item text:start-value="5"><text:p>a</text:p></text:list-item><text:list-item><text:p>b</text:p></text:list-item></text:list>"#,
            "5. a\n6. b\n",
            Kept,
        ),
        row(
            "a second paragraph in an item",
            r#"<text:list text:style-name="Bullets"><text:list-item><text:p>a</text:p><text:p>more of a</text:p></text:list-item><text:list-item><text:p>b</text:p></text:list-item></text:list>"#,
            "- a\n\n  more of a\n\n- b\n",
            Kept,
        ),
        row(
            "a second paragraph in a numbered item",
            r#"<text:list text:style-name="Numbers"><text:list-item><text:p>a</text:p><text:p>more of a</text:p></text:list-item><text:list-item><text:p>b</text:p></text:list-item></text:list>"#,
            "1. a\n\n   more of a\n\n2. b\n",
            Kept,
        ),
        row(
            "code between two numbered items",
            r#"<text:list text:style-name="Numbers" xml:id="l"><text:list-item><text:p>a</text:p></text:list-item></text:list><text:p text:style-name="Preformatted_20_Text">code</text:p><text:list text:style-name="Numbers" text:continue-numbering="true"><text:list-item><text:p>b</text:p></text:list-item></text:list>"#,
            "1. a\n\n```\ncode\n```\n\n2. b\n",
            Kept,
        ),
        row(
            "a number that jumps",
            r#"<text:list text:style-name="Numbers"><text:list-item><text:p>a</text:p></text:list-item><text:list-item text:start-value="7"><text:p>b</text:p></text:list-item><text:list-item><text:p>c</text:p></text:list-item></text:list>"#,
            "1. a\n7) b\n8) c\n",
            Kept,
        ),
        row(
            "two lists after each other",
            r#"<text:list text:style-name="Numbers"><text:list-item><text:p>a</text:p></text:list-item></text:list><text:list text:style-name="Numbers"><text:list-item><text:p>b</text:p></text:list-item></text:list>"#,
            "1. a\n1) b\n",
            Kept,
        ),
        row(
            "a heading in a list",
            r#"<text:list text:style-name="Numbers"><text:list-item><text:h text:outline-level="1">One</text:h></text:list-item></text:list><text:p>x</text:p>"#,
            "# One\n\nx\n",
            Dropped(&["shown number 1."]),
        ),
        row(
            "a table",
            r#"<table:table table:name="Table1"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell><text:p><text:span text:style-name="B">A</text:span></text:p></table:table-cell><table:table-cell><text:p><text:span text:style-name="B">B</text:span></text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>1</text:p></table:table-cell><table:table-cell><text:p>2</text:p></table:table-cell></table:table-row></table:table><text:p>After.</text:p>"#,
            "| A | B |\n| --- | --- |\n| 1 | 2 |\n\nAfter.\n",
            Kept,
        ),
        row(
            "a table whose first row is not bold",
            r#"<table:table table:name="Table1"><table:table-column table:number-columns-repeated="1"/><table:table-row><table:table-cell><text:p>A</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>1</text:p></table:table-cell></table:table-row></table:table><text:p>After.</text:p>"#,
            "| A |\n| --- |\n| 1 |\n\nAfter.\n",
            Changed(&[], &["weight bold on \"A\""]),
        ),
        row(
            "an empty cell",
            r#"<table:table table:name="Table1"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell><text:p><text:span text:style-name="B">A</text:span></text:p></table:table-cell><table:table-cell><text:p><text:span text:style-name="B">B</text:span></text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p/></table:table-cell><table:table-cell><text:p>2</text:p></table:table-cell></table:table-row></table:table><text:p>After.</text:p>"#,
            "| A | B |\n| --- | --- |\n|  | 2 |\n\nAfter.\n",
            Kept,
        ),
        row(
            "merged cells",
            r#"<table:table table:name="Table1"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p><text:span text:style-name="B">A</text:span></text:p></table:table-cell><table:covered-table-cell/></table:table-row><table:table-row><table:table-cell><text:p>1</text:p></table:table-cell><table:table-cell><text:p>2</text:p></table:table-cell></table:table-row></table:table><text:p>After.</text:p>"#,
            "| A |  |\n| --- | --- |\n| 1 | 2 |\n\nAfter.\n",
            Changed(&["merged 2x1"], &["cell 0,1", "paragraph"]),
        ),
        row(
            "two paragraphs in a cell",
            r#"<table:table table:name="Table1"><table:table-column table:number-columns-repeated="1"/><table:table-row><table:table-cell><text:p><text:span text:style-name="B">A</text:span></text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>1</text:p><text:p>2</text:p></table:table-cell></table:table-row></table:table><text:p>After.</text:p>"#,
            "| A |\n| --- |\n| 1<br>2 |\n\nAfter.\n",
            Changed(
                &["text 1", "cell 1,0", "text 2", "paragraph"],
                &["text 1\n2", "line break"],
            ),
        ),
        row(
            "a list in a cell",
            r#"<table:table table:name="Table1"><table:table-column table:number-columns-repeated="1"/><table:table-row><table:table-cell><text:p><text:span text:style-name="B">A</text:span></text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:list text:style-name="Bullets"><text:list-item><text:p>1</text:p></text:list-item><text:list-item><text:p>2</text:p></text:list-item></text:list></table:table-cell></table:table-row></table:table><text:p>After.</text:p>"#,
            "| A |\n| --- |\n| 1<br>2 |\n\nAfter.\n",
            Changed(
                &["bullet 1", "text 1", "bullet 1", "cell 1,0", "text 2"],
                &["text 1\n2", "line break", "paragraph"],
            ),
        ),
        row(
            "a picture in a cell",
            r#"<table:table table:name="Table1"><table:table-column table:number-columns-repeated="1"/><table:table-row><table:table-cell><text:p><text:span text:style-name="B">A</text:span></text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p><draw:frame text:anchor-type="as-char" svg:width="52.917mm" svg:height="26.458mm"><draw:image draw:mime-type="image/png"><office:binary-data>PIC</office:binary-data></draw:image></draw:frame></text:p></table:table-cell></table:table-row></table:table><text:p>After.</text:p>"#,
            "| A |\n| --- |\n| ![](PIC) |\n\nAfter.\n",
            Kept,
        ),
        row(
            "a pipe in a cell",
            r#"<table:table table:name="Table1"><table:table-column table:number-columns-repeated="1"/><table:table-row><table:table-cell><text:p><text:span text:style-name="B">A</text:span></text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>a | b</text:p></table:table-cell></table:table-row></table:table><text:p>After.</text:p>"#,
            "| A |\n| --- |\n| a \\| b |\n\nAfter.\n",
            Kept,
        ),
        row(
            "a line break in a cell",
            r#"<table:table table:name="Table1"><table:table-column table:number-columns-repeated="1"/><table:table-row><table:table-cell><text:p><text:span text:style-name="B">A</text:span></text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>a<text:line-break/>b</text:p></table:table-cell></table:table-row></table:table><text:p>After.</text:p>"#,
            "| A |\n| --- |\n| a<br>b |\n\nAfter.\n",
            Kept,
        ),
    ]
}

fn formatting() -> Vec<Row> {
    vec![
        look(
            "bold",
            r#"fo:font-weight="bold""#,
            "a **word** here\n",
            Kept,
        ),
        look(
            "a weight between",
            r#"fo:font-weight="600""#,
            "a **word** here\n",
            Changed(&["weight 600 on \"word\""], &["weight bold on \"word\""]),
        ),
        look(
            "italic",
            r#"fo:font-style="italic""#,
            "a *word* here\n",
            Kept,
        ),
        look(
            "struck",
            r#"style:text-line-through-style="solid""#,
            "a ~~word~~ here\n",
            Kept,
        ),
        look(
            "monospace",
            r#"fo:font-family="monospace""#,
            "a `word` here\n",
            Kept,
        ),
        look(
            "another font",
            r#"fo:font-family="Liberation Serif""#,
            PLAIN,
            Dropped(&["font Liberation Serif on \"word\""]),
        ),
        look(
            "a size",
            r#"fo:font-size="14pt""#,
            PLAIN,
            Dropped(&["size 14pt on \"word\""]),
        ),
        look(
            "underline",
            r#"style:text-underline-style="solid""#,
            PLAIN,
            Dropped(&["underline solid on \"word\""]),
        ),
        look(
            "a colour",
            r##"fo:color="#ff0000""##,
            PLAIN,
            Dropped(&["colour #ff0000 on \"word\""]),
        ),
        look(
            "a highlight",
            r##"fo:background-color="#ffff00""##,
            PLAIN,
            Dropped(&["highlight #ffff00 on \"word\""]),
        ),
        look(
            "letter spacing",
            r#"fo:letter-spacing="0.1cm""#,
            PLAIN,
            Dropped(&["letter spacing 0.1cm on \"word\""]),
        ),
        look(
            "kerning",
            r#"style:letter-kerning="false""#,
            PLAIN,
            Dropped(&["kerning false on \"word\""]),
        ),
        look(
            "a raised word",
            r#"style:text-position="super 58%""#,
            PLAIN,
            Dropped(&["position super 58% on \"word\""]),
        ),
        look(
            "small capitals",
            r#"fo:font-variant="small-caps""#,
            PLAIN,
            Dropped(&["small capitals small-caps on \"word\""]),
        ),
        look(
            "a change of case",
            r#"fo:text-transform="uppercase""#,
            PLAIN,
            Dropped(&["case uppercase on \"word\""]),
        ),
        look(
            "bold, italic and struck",
            r#"fo:font-weight="bold" fo:font-style="italic" style:text-line-through-style="solid""#,
            "a ***~~word~~*** here\n",
            Kept,
        ),
        row(
            "a character style",
            r#"<text:p>a <text:span text:style-name="Emphasis">word</text:span> here</text:p>"#,
            "a word here\n",
            Dropped(&["character style Emphasis on \"word\""]),
        ),
    ]
}

fn inside_a_line() -> Vec<Row> {
    vec![
        row(
            "a link",
            r#"<text:p>a <text:a xlink:type="simple" xlink:href="https://example.org/a?b=1&amp;c=(2)">word</text:a> here</text:p>"#,
            "a [word](<https://example.org/a?b=1&c=(2)>) here\n",
            Kept,
        ),
        row(
            "an address",
            r#"<text:p><text:a xlink:type="simple" xlink:href="https://example.org/">https://example.org/</text:a></text:p>"#,
            "<https://example.org/>\n",
            Kept,
        ),
        row(
            "a bold link",
            r#"<text:p><text:a xlink:type="simple" xlink:href="https://example.org/"><text:span text:style-name="B">word</text:span></text:a></text:p>"#,
            "[**word**](https://example.org/)\n",
            Kept,
        ),
        row("a tab", "<text:p>a<text:tab/>b</text:p>", "a\tb\n", Kept),
        row(
            "several spaces",
            r#"<text:p>a<text:s text:c="3"/>b</text:p>"#,
            "a   b\n",
            Kept,
        ),
        row(
            "a space at the start",
            "<text:p><text:s/>a</text:p>",
            "a\n",
            Changed(&["text  a"], &["text a"]),
        ),
        row(
            "a line break",
            "<text:p>a<text:line-break/>b</text:p>",
            "a\\\nb\n",
            Kept,
        ),
        row(
            "a line break in a heading",
            r#"<text:h text:outline-level="1">a<text:line-break/>b</text:h>"#,
            "# a b\n",
            Changed(&["text a\nb", "line break"], &["text a b"]),
        ),
        row(
            "a bookmark",
            r#"<text:p>a<text:bookmark text:name="here"/>b</text:p>"#,
            "ab\n",
            Dropped(&["bookmark"]),
        ),
        row(
            "a field",
            r#"<text:p>on <text:date text:date-value="2026-08-16">16/08/26</text:date> here</text:p>"#,
            "on 16/08/26 here\n",
            Dropped(&["field"]),
        ),
        row(
            "a footnote",
            r#"<text:p>a<text:note text:id="n" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>Note.</text:p></text:note-body></text:note> b</text:p>"#,
            "a[^1] b\n\n[^1]: Note.\n",
            Changed(
                &["text a1 b", "note footnote Note."],
                &[
                    "text a[^1] b",
                    "font monospace on \"[^1]\"",
                    "character style Markdown_20_Source on \"[^1]\"",
                    "paragraph",
                    "paragraph style Markdown_20_Source",
                    "text [^1]: Note.",
                ],
            ),
        ),
        row(
            "an endnote",
            r#"<text:p>a<text:note text:id="n" text:note-class="endnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>Note.</text:p></text:note-body></text:note> b</text:p>"#,
            "a[^1] b\n\n[^1]: Note.\n",
            Changed(
                &["text a1 b", "note endnote Note."],
                &[
                    "text a[^1] b",
                    "font monospace on \"[^1]\"",
                    "character style Markdown_20_Source on \"[^1]\"",
                    "paragraph",
                    "paragraph style Markdown_20_Source",
                    "text [^1]: Note.",
                ],
            ),
        ),
        row(
            "a note with a mark of its own",
            r#"<text:p>a<text:note text:id="n" text:note-class="footnote"><text:note-citation text:label="*">*</text:note-citation><text:note-body><text:p>Note.</text:p></text:note-body></text:note> b</text:p>"#,
            "a[^1] b\n\n[^1]: Note.\n",
            Changed(
                &["text a* b", "note footnote Note.", "note label *"],
                &[
                    "text a[^1] b",
                    "font monospace on \"[^1]\"",
                    "character style Markdown_20_Source on \"[^1]\"",
                    "paragraph",
                    "paragraph style Markdown_20_Source",
                    "text [^1]: Note.",
                ],
            ),
        ),
        row(
            "a picture",
            r#"<text:p>a <draw:frame text:anchor-type="as-char" svg:width="52.917mm" svg:height="26.458mm"><draw:image draw:mime-type="image/png"><office:binary-data>PIC</office:binary-data></draw:image></draw:frame> b</text:p>"#,
            "a ![](PIC) b\n",
            Kept,
        ),
        row(
            "a picture's size",
            r#"<text:p><draw:frame text:anchor-type="as-char" svg:width="4cm" svg:height="1cm"><draw:image draw:mime-type="image/png"><office:binary-data>PIC</office:binary-data></draw:image></draw:frame></text:p>"#,
            "![](PIC)\n",
            Changed(
                &["picture width 4cm", "picture height 1cm"],
                &["picture width 52.917mm", "picture height 26.458mm"],
            ),
        ),
        row(
            "a picture beside the text",
            r#"<text:p><draw:frame text:anchor-type="paragraph" svg:width="52.917mm" svg:height="26.458mm"><draw:image draw:mime-type="image/png"><office:binary-data>PIC</office:binary-data></draw:image></draw:frame>a</text:p>"#,
            "![](PIC)a\n",
            Changed(&["picture anchor paragraph"], &["picture anchor as-char"]),
        ),
        row(
            "a picture's title",
            r#"<text:p><draw:frame text:anchor-type="as-char" svg:width="52.917mm" svg:height="26.458mm"><draw:image draw:mime-type="image/png"><office:binary-data>PIC</office:binary-data></draw:image><svg:title>A cat</svg:title></draw:frame></text:p>"#,
            "![A cat](PIC)\n",
            Kept,
        ),
        row(
            "a picture's description",
            r#"<text:p><draw:frame text:anchor-type="as-char" svg:width="52.917mm" svg:height="26.458mm"><draw:image draw:mime-type="image/png"><office:binary-data>PIC</office:binary-data></draw:image><svg:desc>A cat on a mat</svg:desc></draw:frame></text:p>"#,
            "![A cat on a mat](PIC)\n",
            Changed(
                &["picture description A cat on a mat"],
                &["picture title A cat on a mat"],
            ),
        ),
        row(
            "a picture's title and description",
            r#"<text:p><draw:frame text:anchor-type="as-char" svg:width="52.917mm" svg:height="26.458mm"><draw:image draw:mime-type="image/png"><office:binary-data>PIC</office:binary-data></draw:image><svg:title>A cat</svg:title><svg:desc>A cat on a mat</svg:desc></draw:frame></text:p>"#,
            "![A cat](PIC \"A cat on a mat\")\n",
            Kept,
        ),
        row(
            "what Markdown would read as its own",
            "<text:p>*a* _b_ `c` [d](e) &lt;f&gt; # g</text:p><text:p>- h</text:p><text:p>1. i</text:p><text:p># j</text:p><text:p>&gt; k</text:p>",
            "\\*a\\* \\_b\\_ \\`c\\` \\[d\\](e) \\<f> # g\n\n\\- h\n\n1\\. i\n\n\\# j\n\n\\> k\n",
            Kept,
        ),
    ]
}

/// A PNG header saying 200 × 100 pixels, which is all a size is read from.
fn png() -> Vec<u8> {
    let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    data.extend_from_slice(&200u32.to_be_bytes());
    data.extend_from_slice(&100u32.to_be_bytes());
    data
}

fn read_odt(row: &Row) -> Document {
    use base64::Engine as _;
    let picture = base64::engine::general_purpose::STANDARD.encode(png());
    let odt = row.odt.replace("PIC", &picture);
    let look = row.look;
    let flat = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
 xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
 xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
 xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
 xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
 xmlns:xlink="http://www.w3.org/1999/xlink"
 office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:automatic-styles>
  <style:style style:name="T" style:family="text"><style:text-properties {look}/></style:style>
  <style:style style:name="B" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
  <style:style style:name="I" style:family="text"><style:text-properties fo:font-style="italic"/></style:style>
  <style:style style:name="Break" style:family="paragraph"><style:paragraph-properties fo:break-before="page"/></style:style>
  <text:list-style style:name="Bullets"><text:list-level-style-bullet text:level="1" text:bullet-char="•"/><text:list-level-style-bullet text:level="2" text:bullet-char="◦"/></text:list-style>
  <text:list-style style:name="Numbers"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/><text:list-level-style-number text:level="2" style:num-format="1" style:num-suffix="."/></text:list-style>
 </office:automatic-styles>
 <office:body><office:text>{odt}</office:text></office:body>
</office:document>"#
    );
    odf::read(flat.as_bytes()).unwrap_or_else(|e| panic!("{}: {e}", row.name))
}

fn to_markdown(doc: &Document) -> String {
    let pictures = commonmark::Pictures::Files {
        dir: "files".to_owned(),
    };
    let mut out = commonmark::export(doc, 0..doc.blocks.len(), &pictures);
    for picture in &out.pictures {
        out.markdown = out.markdown.replace(&picture.path, "PIC");
    }
    out.markdown
}

fn to_odt(markdown: &str) -> Document {
    let doc = commonmark::document(markdown, &|name| (!name.contains(':')).then(png));
    odf::read(&grind_text::write_bytes(&doc, Form::Package).unwrap()).unwrap()
}

/// The names of an enum's variants, and which one a value is: a variant without a name does not
/// compile.
macro_rules! variants {
    ($name:ident, $all:ident, $ty:ty, $($pat:pat => $label:literal),+ $(,)?) => {
        const $all: &[&str] = &[$($label),+];
        fn $name(value: &$ty) -> &'static str {
            match value { $($pat => $label),+ }
        }
    };
}

variants!(block_kind, BLOCK_KINDS, BlockKind,
    BlockKind::Paragraph => "paragraph",
    BlockKind::Heading { .. } => "heading",
    BlockKind::ListItem { numbered: false, .. } => "bullet",
    BlockKind::ListItem { numbered: true, .. } => "number",
);
variants!(run_kind, RUN_KINDS, Run,
    Run::Text { .. } => "text",
    Run::Tab => "tab",
    Run::Break => "line break",
    Run::Bookmark { .. } => "bookmark",
    Run::Image { .. } => "picture",
    Run::Note(_) => "note",
    Run::Kept { .. } => "field",
);

/// What a document says, one sentence for each thing, as `(name, value)`. `None` is a thing this
/// document could say and does not.
type Facts = Vec<(&'static str, Option<String>)>;

fn char_facts(style: &CharStyle) -> Facts {
    let CharStyle {
        font_family,
        font_size,
        font_weight,
        font_style,
        underline,
        line_through,
        color,
        background,
        letter_spacing,
        letter_kerning,
        text_position,
        font_variant,
        text_transform,
        // Where the formatting was read from, not formatting.
        origin: _,
    } = style;
    vec![
        ("font", font_family.clone()),
        ("size", font_size.clone()),
        ("weight", font_weight.clone()),
        ("slant", font_style.clone()),
        ("underline", underline.clone()),
        ("struck", line_through.clone()),
        ("colour", color.clone()),
        ("highlight", background.clone()),
        ("letter spacing", letter_spacing.clone()),
        ("kerning", letter_kerning.clone()),
        ("position", text_position.clone()),
        ("small capitals", font_variant.clone()),
        ("case", text_transform.clone()),
    ]
}

fn run_facts(run: &Run) -> Facts {
    match run {
        Run::Text {
            text: _,
            style,
            props,
            href,
        } => {
            let mut facts = char_facts(props);
            facts.push(("character style", style.clone()));
            facts.push(("link", href.clone()));
            facts
        }
        Run::Image {
            mime,
            data: _,
            width,
            height,
            anchor,
            title,
            description,
        } => vec![
            ("picture", Some(mime.clone())),
            ("picture width", width.clone()),
            ("picture height", height.clone()),
            ("picture anchor", anchor.clone()),
            ("picture title", title.clone()),
            ("picture description", description.clone()),
        ],
        Run::Note(note) => {
            let class = if note.endnote { "endnote" } else { "footnote" };
            let text: Vec<String> = note.paragraphs.iter().map(|p| p.text(1, 1)).collect();
            vec![
                ("note", Some(format!("{class} {}", text.join(" / ")))),
                ("note label", note.label.clone()),
            ]
        }
        other => vec![(run_kind(other), Some(String::new()))],
    }
}

fn block_facts(doc: &Document, block: &Block) -> Facts {
    let Block {
        id: _,
        kind,
        style,
        cell,
        runs,
        generated,
        section,
        page_break,
    } = block;
    // Read from a file, a break is its style's.
    let breaks = *page_break
        || style.as_ref().and_then(|name| {
            doc.paragraph_styles
                .get(name)?
                .props
                .break_before
                .as_deref()
        }) == Some("page");
    let level = match kind {
        BlockKind::Paragraph => String::new(),
        BlockKind::Heading { level } => level.to_string(),
        BlockKind::ListItem { depth, .. } => depth.to_string(),
    };
    let mut facts = vec![
        (block_kind(kind), Some(level)),
        ("paragraph style", style.clone()),
        ("generated", generated.as_ref().map(|_| String::new())),
        ("section", section.map(|n| n.to_string())),
        ("page break", breaks.then(String::new)),
    ];
    if let Some(Cell {
        table: _,
        row,
        column,
        columns_spanned,
        rows_spanned,
    }) = cell
    {
        let spans = (columns_spanned, rows_spanned) != (&1, &1);
        facts.push(("cell", Some(format!("{row},{column}"))));
        facts.push((
            "merged",
            spans.then(|| format!("{columns_spanned}x{rows_spanned}")),
        ));
    }
    if runs.iter().any(|run| run_kind(run) == "text") {
        facts.push(("text", Some(block.text())));
    }
    // What is the same from one run to the next is said once: where runs are cut means nothing.
    let mut said: Vec<(&'static str, String, String)> = Vec::new();
    let mut before: Vec<usize> = Vec::new();
    for run in runs {
        let mut now = Vec::new();
        for (name, value) in run_facts(run) {
            let Some(value) = value else {
                facts.push((name, None));
                continue;
            };
            let on = match run {
                Run::Text { text, .. } => text.as_str(),
                _ => "",
            };
            let same = before
                .iter()
                .find(|&&n| said[n].0 == name && said[n].1 == value);
            if let (Some(&n), Run::Text { .. }) = (same, run) {
                said[n].2.push_str(on);
                now.push(n);
            } else {
                now.push(said.len());
                said.push((name, value, on.to_owned()));
            }
        }
        before = now;
    }
    facts.extend(said.into_iter().map(|(name, value, on)| {
        let on = if on.is_empty() {
            on
        } else {
            format!(" on {on:?}")
        };
        (name, Some(format!("{value}{on}")))
    }));
    facts
}

fn facts(doc: &Document) -> Vec<Facts> {
    let app = App::new();
    app.open_bytes("doc.fodt", &odf::write(doc, Form::Flat).unwrap())
        .unwrap();
    let view = app.get_viewport(0..doc.blocks.len());
    let mut all: Vec<Facts> = doc.blocks.iter().map(|b| block_facts(doc, b)).collect();
    for (facts, shown) in all.iter_mut().zip(view.iter()) {
        let number = shown
            .label
            .clone()
            .filter(|label| label.starts_with(|c: char| c.is_ascii_digit()));
        facts.push(("shown number", number));
    }
    all
}

fn said(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    for (name, value) in facts(doc).into_iter().flatten() {
        if let Some(value) = value {
            out.push(format!("{name} {value}").trim_end().to_owned());
        }
    }
    out
}

/// What is in `a` and not in `b`, a thing said twice counted twice.
fn without(a: &[String], b: &[String]) -> Vec<String> {
    let mut b = b.to_vec();
    a.iter()
        .filter(|line| {
            let at = b.iter().position(|other| other == *line);
            at.map(|at| b.remove(at)).is_none()
        })
        .cloned()
        .collect()
}

#[test]
fn what_markdown_keeps_of_a_document_is_what_the_list_says() {
    let mut wrong = Vec::new();
    for row in rows() {
        let doc = read_odt(&row);
        let markdown = to_markdown(&doc);
        if markdown != row.markdown {
            wrong.push(format!(
                "{}: written as {markdown:?}, listed as {:?}",
                row.name, row.markdown
            ));
        }
        let (was, is) = (said(&doc), said(&to_odt(&markdown)));
        let (gone, came) = (without(&was, &is), without(&is, &was));
        let texts = |said: &[String], but: &[String]| -> Vec<String> {
            let mut said = without(said, but);
            said.retain(|line| line.starts_with("text "));
            said
        };
        if texts(&was, &gone) != texts(&is, &came) {
            wrong.push(format!("{}: in another order: {was:?}, {is:?}", row.name));
        }
        let (dropped, instead): (&[&str], &[&str]) = match row.back {
            Kept => (&[], &[]),
            Dropped(gone) => (gone, &[]),
            Changed(gone, came) => (gone, came),
        };
        if gone != dropped || came != instead {
            wrong.push(format!("{}: gone {gone:?}, came {came:?}", row.name));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Markdown that has no ODF of its own, or is spelled another way than an export spells it: what is
/// left of it after a save as ODF, exported again.
const SOURCES: &[(&str, &str, &str)] = &[
    (
        "other spellings",
        "Title\n=====\n\n* __a__ _b_\n\n~~~\nc\n~~~\n",
        "# Title\n\n- **a** *b*\n\n```\nc\n```\n",
    ),
    ("a wrapped paragraph", "one\ntwo\n", "one two\n"),
    (
        "a reference link",
        "[a][x]\n\n[x]: https://example.org/\n",
        "[a](https://example.org/)\n\n[x]: https://example.org/\n",
    ),
    ("a fence's language", "```rust\na\n```\n", "```\na\n```\n"),
    ("indented code", "    a\n    b\n", "```\na\nb\n```\n"),
    ("a block quote", "> a\n>\n> - b\n", "a\n\n- b\n"),
    ("a rule", "a\n\n---\n\nb\n", "a\n\n---\n\nb\n"),
    ("a task list", "- [ ] a\n- [x] b\n", "- [ ] a\n- [x] b\n"),
    (
        "aligned columns",
        "| A | B |\n| :-: | --: |\n| 1 | 2 |\n",
        "| A | B |\n| --- | --- |\n| 1 | 2 |\n",
    ),
    ("inline HTML", "a <kbd>b</kbd> c\n", "a <kbd>b</kbd> c\n"),
    (
        "inline HTML over two lines",
        "a <!-- b\n  c --> d <b\nid=\"e\">f</b>\n",
        "a <!-- b\n  c --> d <b\nid=\"e\">f</b>\n",
    ),
    (
        "a line break between two tags",
        "a<b>\\\n</b>\n",
        "a<b>\\\n</b>\n",
    ),
    (
        "a picture that is not found, over two lines",
        "a ![b\nc](https://example.org/a.png)\n",
        "a ![b\nc](https://example.org/a.png)\n",
    ),
    (
        "an HTML block",
        "<div>\n  a\n</div>\n\nb\n",
        "<div>\n  a\n</div>\n\nb\n",
    ),
    (
        "a comment",
        "a\n\n<!-- b -->\n\nc\n",
        "a\n\n<!-- b -->\n\nc\n",
    ),
    (
        "front matter",
        "---\ntitle: a\n---\n\nb\n",
        "---\ntitle: a\n---\n\nb\n",
    ),
    (
        "a footnote with a name",
        "a[^x].\n\n[^x]: Note.\n",
        "a[^x].\n\n[^x]: Note.\n",
    ),
    (
        "a picture that is not found",
        "![a](https://example.org/a.png)\n",
        "![a](https://example.org/a.png)\n",
    ),
    (
        "code in a numbered item",
        "1. a\n\n   ```\n   b\n   ```\n2. c\n",
        "1. a\n\n```\nb\n```\n\n2. c\n",
    ),
    (
        "code between two nested items",
        "1. a\n   - b\n\n     ```\n     c\n     ```\n   - d\n2. e\n",
        "1. a\n   - b\n\n     ```\n     c\n     ```\n\n   - d\n2. e\n",
    ),
    (
        "a table between two nested items",
        "- a\n  - b\n\n    | A |\n    | --- |\n    | 1 |\n  - c\n",
        "- a\n  - b\n\n    | A |\n    | --- |\n    | 1 |\n\n  - c\n",
    ),
    (
        "a table in a numbered item",
        "1. a\n\n   | A |\n   | --- |\n   | 1 |\n2. c\n",
        "1. a\n\n| A |\n| --- |\n| 1 |\n\n2. c\n",
    ),
    (
        "lists nested under a paragraph",
        "1. a\n\n   b\n\n   1. c\n\n   d\n\n   1. e\n2. f\n",
        "1. a\n\n   b\n\n   1. c\n\n   d\n\n   1) e\n2. f\n",
    ),
    (
        "other line breaks in a cell",
        "| A |\n| --- |\n| 1<br/>2<BR>3 |\n",
        "| A |\n| --- |\n| 1<br>2<br>3 |\n",
    ),
];

/// The other way: what a row was written as is, saved as ODF, written the same again, and so is
/// what [`SOURCES`] says.
#[test]
fn markdown_saved_as_odf_is_the_markdown_the_list_says() {
    let rows = rows();
    let own = rows
        .iter()
        .map(|row| (row.name, row.markdown, row.markdown));
    let mut wrong = Vec::new();
    for (name, markdown, want) in own.chain(SOURCES.iter().copied()) {
        let again = to_markdown(&to_odt(markdown));
        if again != want {
            wrong.push(format!("{name}: {again:?}, listed as {want:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Everything [`Facts`] can say of a document, some row's document says.
#[test]
fn the_list_has_a_row_for_everything_the_model_has() {
    let mut names: BTreeSet<&str> = BLOCK_KINDS.iter().chain(RUN_KINDS).copied().collect();
    let mut seen = BTreeSet::new();
    for row in rows() {
        for (name, value) in facts(&read_odt(&row)).into_iter().flatten() {
            names.insert(name);
            if value.is_some() {
                seen.insert(name);
            }
        }
    }
    let missing: Vec<_> = names.difference(&seen).collect();
    assert!(missing.is_empty(), "no row has {missing:?}");
}
