// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Projecting a text document: one pass, one node per block, nothing to fold except tables. What a
//! line's text looks like is [`super::inline`]'s.

use grind_core::DocumentKind;
use grind_core::projection::{Emitter, Projection};

use super::inline;
use crate::loc;
use crate::model::{Block, BlockKind, Document, Run};
use crate::table_look::same_shares;

/// Project a document: the text, and the token and span maps beside it.
#[must_use]
pub(crate) fn project(doc: &Document) -> Projection {
    let mut out = Emitter::new();
    out.header(DocumentKind::Text);
    out.blank();
    let mut index = 0;
    while index < doc.blocks.len() {
        // A table folds the same run `odf::write` does.
        if let Some(range) = doc.table(index) {
            write_table(&mut out, doc, range.clone());
            index = range.end;
            continue;
        }
        // An index's generated entries are left out, a named gap (`doc/projection-text.md`).
        if doc.blocks[index].generated.is_none() {
            write_block(&mut out, doc, index, &doc.blocks[index]);
        }
        index += 1;
    }
    out.finish()
}

/// A table's column shares in percent, to a hundredth and never none, which would not read back:
/// `30 70`. Shares that come to a hundred but for that rounding are percents already.
fn percent(shares: &[f64]) -> String {
    let sum: f64 = shares.iter().sum();
    let rounding = 0.01 * shares.len() as f64;
    let total = if (sum - 100.0).abs() <= rounding {
        100.0
    } else {
        sum
    };
    let each: Vec<String> = shares
        .iter()
        .map(|share| {
            ((share / total * 10_000.0).round() / 100.0)
                .max(0.01)
                .to_string()
        })
        .collect();
    each.join(" ")
}

/// One `table` node: rows of cells, each holding its blocks. A row's position and a cell's
/// preceding columns give the coordinates, so a hand-written table needs no numbers, and a merged
/// cell moves later ones along with `span=`. Cells are written row by row.
fn write_table(out: &mut Emitter, doc: &Document, range: std::ops::Range<usize>) {
    let Some(name) = doc.blocks[range.start]
        .cell
        .as_ref()
        .map(|cell| cell.table.clone())
    else {
        return;
    };
    let (rows, columns) = doc.table_extent(range.clone());
    let header = doc.table_looks.get(&name);
    out.begin("table");
    out.arg_string(&name);
    if let Some(look) = header
        && !same_shares(&look.columns, &[])
    {
        out.prop("columns", percent(&look.columns));
    }
    out.open();
    for row in 0..rows.max(1) {
        out.begin("row");
        if header.is_some_and(|look| look.header_rows.contains(&row)) {
            out.prop("header", true);
        }
        out.open();
        let mut column = 0;
        while column < columns.max(1) {
            let at = range.clone().find(|index| {
                doc.blocks[*index]
                    .cell
                    .as_ref()
                    .is_some_and(|c| c.row == row && c.column == column)
            });
            let Some(at) = at else {
                // A position no block names: covered by a span (whose `span=` moves the reader's
                // counter past it) or a hole, written as an empty cell either way.
                let covered = doc.blocks[range.clone()]
                    .iter()
                    .filter_map(|block| block.cell.as_ref())
                    .any(|cell| cell.covers(row, column));
                if !covered {
                    out.begin("cell");
                    out.end();
                }
                column += 1;
                continue;
            };
            let cell = doc.blocks[at].cell.clone().expect("found by its cell");
            out.begin("cell");
            if cell.columns_spanned > 1 {
                out.prop("span", i128::from(cell.columns_spanned));
            }
            if cell.rows_spanned > 1 {
                out.prop("rows", i128::from(cell.rows_spanned));
            }
            let content: Vec<usize> = range
                .clone()
                .filter(|index| {
                    doc.blocks[*index]
                        .cell
                        .as_ref()
                        .is_some_and(|c| c.is_same(&cell))
                })
                .collect();
            out.open();
            for index in content {
                write_block(out, doc, index, &doc.blocks[index]);
            }
            out.close();
            column += cell.columns_spanned.max(1);
        }
        out.close();
    }
    out.close();
}

/// The projection this document was read from, with edited blocks put back in place (R6). `None`
/// means regenerate: the sequence moved, or an edited block sits nowhere the file spelled. A block
/// is one node, so an edit is one patch; an image is dropped either way, having no spelling.
#[must_use]
pub(crate) fn splice(doc: &Document) -> Option<String> {
    let source = doc.projection_source.as_deref()?;
    // The sequence moved, so `p12` in the file is no longer `p12` in the model.
    if doc.edits.structural {
        return None;
    }
    let mut patches = Vec::with_capacity(doc.edits.blocks.len());
    for (index, block) in doc.blocks.iter().enumerate() {
        if !doc.edits.blocks.contains(&block.id) {
            continue;
        }
        let site = source.site(&loc::format(index))?;
        let mut out = Emitter::new();
        write_block(&mut out, doc, index, block);
        // The emitter ends a node with a newline; the span it is going into stops before the one
        // already in the file.
        patches.push((
            site.span.clone(),
            out.finish().into_text().trim_end().to_owned(),
        ));
    }
    source.splice(patches)
}

fn write_block(out: &mut Emitter, doc: &Document, index: usize, block: &Block) {
    match &block.kind {
        BlockKind::Paragraph => out.begin("p"),
        BlockKind::Heading { level } => {
            out.begin("h");
            out.arg(i128::from(*level));
        }
        BlockKind::ListItem { depth, .. } => {
            out.begin("li");
            out.arg(i128::from(*depth));
        }
    }

    // An image has no spelling (`doc/projection-text.md`), so it is dropped and the prose around
    // it kept; deciding that is the writer's, not `inline::write`'s.
    let spelled = inline::write(&block.runs).or_else(|| {
        let without: Vec<Run> = block
            .runs
            .iter()
            .filter(|run| !matches!(run, Run::Image { .. }))
            .cloned()
            .collect();
        inline::write(&without)
    });
    if let Some(line) = spelled {
        if line.raw {
            out.arg_raw(&line.text);
        } else {
            out.arg_string(&line.text);
        }
    }

    if let BlockKind::ListItem { numbered: true, .. } = block.kind {
        out.prop("numbered", true);
    }
    // The block's own `text:style-name`, kept as a name.
    if let Some(style) = &block.style {
        out.prop("style", style.as_str());
    }

    // Every address this block answers to, so a go-to box and `--anchors` speak `loc.rs`'s whole
    // vocabulary.
    out.anchor(loc::format(index));
    if let Some(path) = loc::outline_path(doc, index) {
        out.anchor(loc::format_outline(&path));
    }
    for run in &block.runs {
        if let Run::Bookmark { name } = run {
            out.anchor(format!("#{name}"));
        }
    }
    out.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projected(doc: &Document) -> String {
        project(doc).into_text()
    }

    #[test]
    fn a_position_under_a_merged_cell_gets_no_node_and_a_hole_gets_an_empty_one() {
        let source = r#"grind text

table "T" {
    row {
        cell { p "a" }
        cell span=2 rows=2 { p "b" }
        cell { p "c" }
    }
    row {
        cell { p "d" }
        cell { p "e" }
    }
    row {
        cell { p "f" }
        cell { p "g" }
        cell { p "h" }
        cell { p "i" }
    }
}
p "after"
"#;
        let mut doc = crate::projection::read(source).unwrap();
        let shape = |doc: &Document| -> Vec<String> {
            projected(doc)
                .split("row {")
                .skip(1)
                .map(|row| {
                    row.lines()
                        .map(str::trim)
                        .filter_map(|line| line.strip_prefix("cell").or(line.strip_prefix("p ")))
                        .map(|line| line.trim_end_matches('{').trim().to_owned())
                        .collect::<Vec<_>>()
                        .join("|")
                })
                .collect()
        };
        assert_eq!(
            shape(&doc),
            [
                r#"|"a"|span=2 rows=2|"b"||"c""#,
                r#"|"d"||"e""#,
                r#"|"f"||"g"||"h"||"i"|"after""#
            ],
            "{}",
            projected(&doc)
        );
        // No block says anything about the cells of "d" and "h".
        doc.blocks
            .retain(|block| !["d", "h"].contains(&block.text().as_str()));
        assert_eq!(
            shape(&doc)[1..],
            [r#"||"e""#, r#"|"f"||"g"|||"i"|"after""#],
            "{}",
            projected(&doc)
        );
    }

    #[test]
    fn an_indexs_entries_are_left_out_and_what_is_beside_them_is_not() {
        let mut doc = crate::projection::read("grind text\np \"a\"\np \"b\"\np \"c\"\n").unwrap();
        doc.blocks[1].generated = Some(Box::new(crate::model::Generated {
            index: 1,
            contents: None,
            carried: true,
        }));
        let text = projected(&doc);
        assert!(text.contains("\"a\"") && text.contains("\"c\""), "{text}");
        assert!(!text.contains("\"b\""), "{text}");
    }
}
