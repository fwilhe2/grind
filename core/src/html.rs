// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A table on the clipboard as HTML, both ways: the rows of text a spreadsheet, a word processor
//! or a web page put there, and a table to put there for them. **\[GENERIC\]**
//!
//! Only what a pasted table needs is read: rows, cells, a cell's columns spanned, line breaks and
//! character references. Markup inside a cell is dropped and its text kept; a table inside a cell
//! reads as that cell's text.

/// The rows of the first table in `html`, each a row's cells as the text they show — `None`
/// when there is no table. A cell spanning columns is followed by empty cells for the rest.
#[must_use]
pub fn table_from_html(html: &str) -> Option<Vec<Vec<String>>> {
    let start = find_tag(html, 0, "table")?;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut cell: Option<(String, usize)> = None;
    let mut depth = 0usize;
    let mut at = start;
    while let Some(open) = html[at..].find('<').map(|i| at + i) {
        if let Some((text, _)) = cell.as_mut() {
            text.push_str(&html[at..open]);
        }
        let rest = &html[open..];
        if rest.starts_with("<!--") {
            at = rest.find("-->").map_or(html.len(), |end| open + end + 3);
            continue;
        }
        let Some(close) = rest.find('>') else {
            break;
        };
        let tag = &rest[1..close];
        at = open + close + 1;
        let (end, name) = match tag.strip_prefix('/') {
            Some(name) => (true, name),
            None => (false, tag),
        };
        let name_end = name
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(name.len());
        let lower = name[..name_end].to_ascii_lowercase();
        match (lower.as_str(), end) {
            ("table", false) => depth += 1,
            ("table", true) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            _ if depth > 1 => {
                if lower == "br" {
                    push_break(&mut cell);
                }
            }
            ("tr", false) => {
                finish(&mut cell, &mut rows);
                rows.push(Vec::new());
            }
            ("td" | "th", false) => {
                finish(&mut cell, &mut rows);
                cell = Some((String::new(), span(name)));
            }
            ("td" | "th", true) => finish(&mut cell, &mut rows),
            ("br", false) => push_break(&mut cell),
            (name, true) if !INLINE.contains(&name) => push_break(&mut cell),
            ("style" | "script", false) => {
                let closing = format!("</{lower}");
                at = html[at..]
                    .to_ascii_lowercase()
                    .find(&closing)
                    .map_or(html.len(), |i| at + i);
            }
            _ => {}
        }
    }
    finish(&mut cell, &mut rows);
    rows.retain(|row| !row.is_empty());
    (!rows.is_empty()).then_some(rows)
}

/// `rows` as an HTML document holding one table, for a clipboard: every other program that takes
/// a pasted table reads this.
#[must_use]
pub fn table_to_html(rows: &[Vec<String>]) -> String {
    let mut out = String::from("<html><head><meta charset=\"utf-8\"></head><body><table>");
    for row in rows {
        out.push_str("<tr>");
        for cell in row {
            out.push_str("<td>");
            for (i, line) in cell.split('\n').enumerate() {
                if i > 0 {
                    out.push_str("<br>");
                }
                escape(line, &mut out);
            }
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</table></body></html>");
    out
}

/// Where the first `<name` tag starts, at or after `from`, in any case.
fn find_tag(html: &str, from: usize, name: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{name}");
    let mut at = from;
    while let Some(found) = lower[at..].find(&needle).map(|i| at + i) {
        let after = lower.as_bytes().get(found + needle.len());
        if after.is_none_or(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/') {
            return Some(found);
        }
        at = found + needle.len();
    }
    None
}

/// How many columns a `td` or `th` tag spans: its `colspan`, at least one.
fn span(tag: &str) -> usize {
    let lower = tag.to_ascii_lowercase();
    let Some(at) = lower.find("colspan") else {
        return 1;
    };
    let value = lower[at + "colspan".len()..]
        .trim_start()
        .strip_prefix('=')
        .unwrap_or_default()
        .trim_start()
        .trim_start_matches(['"', '\'']);
    let digits = value
        .find(|c: char| !c.is_ascii_digit())
        .map_or(value, |end| &value[..end]);
    digits.parse().unwrap_or(1).clamp(1, 1000)
}

/// The elements that run on in a line; the end of any other inside a cell ends a line, as a
/// paragraph does in a word processor's table.
const INLINE: [&str; 17] = [
    "a", "abbr", "b", "big", "code", "em", "font", "i", "mark", "s", "small", "span", "strike",
    "strong", "sub", "sup", "u",
];

/// A line break inside the cell being read, kept apart from the spaces HTML collapses.
const BREAK: char = '\u{2028}';

fn push_break(cell: &mut Option<(String, usize)>) {
    if let Some((text, _)) = cell.as_mut() {
        text.push(BREAK);
    }
}

/// End the cell being read, if one is, and put it in the last row — with an empty cell after it
/// for each further column it spans.
fn finish(cell: &mut Option<(String, usize)>, rows: &mut Vec<Vec<String>>) {
    let Some((text, span)) = cell.take() else {
        return;
    };
    if rows.is_empty() {
        rows.push(Vec::new());
    }
    let row = rows.last_mut().expect("a row was just ensured");
    row.push(shown(&text));
    row.extend(std::iter::repeat_n(String::new(), span - 1));
}

/// A cell's source as the text it shows: character references decoded, runs of white space one
/// space, line breaks kept, the ends trimmed.
fn shown(source: &str) -> String {
    let decoded = decode(source);
    let lines: Vec<String> = decoded
        .split(BREAK)
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    lines.join("\n").trim_matches('\n').to_owned()
}

fn decode(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let reference = rest
            .find(';')
            .filter(|&end| end <= 10)
            .and_then(|end| Some((character(&rest[1..end])?, end)));
        if let Some((c, end)) = reference {
            out.push(c);
            rest = &rest[end + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The character a reference's name or number stands for: the five XML ones, the non-breaking
/// space (as a space, which is what a pasted cell means by it), and numeric references.
fn character(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            match char::from_u32(code)? {
                '\u{a0}' => ' ',
                c => c,
            }
        }
    })
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter()
            .map(|row| row.iter().map(|&cell| cell.to_owned()).collect())
            .collect()
    }

    #[test]
    fn a_spreadsheets_table_reads_as_its_shown_text() {
        let html = "<html><body><!--StartFragment--><table border=0 width=128>\
            <col width=64><tr height=20>\
            <td height=20 class=xl65 width=64>Region</td><td class=xl65 width=64>Sales</td></tr>\
            <tr><td>North &amp; East</td><td align=right>1,234.50</td></tr>\
            <!--EndFragment--></table></body></html>";
        assert_eq!(
            table_from_html(html),
            Some(rows(&[&["Region", "Sales"], &["North & East", "1,234.50"]]))
        );
    }

    #[test]
    fn markup_inside_a_cell_is_dropped_and_its_text_kept() {
        let html = "<TABLE><TBODY><TR><TH>A <b>bold</b>\n   claim</TH>\
            <TD><font face=Arial>first<br>second</font></TD></TR></TBODY></TABLE>";
        assert_eq!(
            table_from_html(html),
            Some(rows(&[&["A bold claim", "first\nsecond"]]))
        );
    }

    #[test]
    fn a_word_processors_paragraphs_in_a_cell_are_its_lines() {
        let html = "<table><tr><td><P class=MsoNormal>One <span>line</span></P>\n\
            <P class=MsoNormal>Two<o:p></o:p></P></td></tr></table>";
        assert_eq!(table_from_html(html), Some(rows(&[&["One line\nTwo"]])));
    }

    #[test]
    fn a_spanning_cell_leaves_its_columns_empty() {
        let html = "<table><tr><td colspan=\"3\">Total</td><td>9</td></tr></table>";
        assert_eq!(
            table_from_html(html),
            Some(rows(&[&["Total", "", "", "9"]]))
        );
    }

    #[test]
    fn references_are_decoded_and_a_stray_ampersand_kept() {
        let html = "<table><tr><td>&lt;5&gt; &#8364;&#x20AC;&nbsp;R&D &copy</td></tr></table>";
        assert_eq!(table_from_html(html), Some(rows(&[&["<5> €€ R&D &copy"]])));
    }

    #[test]
    fn a_table_in_a_cell_is_that_cells_text() {
        let html = "<table><tr><td>outer<table><tr><td>inner</td></tr></table></td>\
            <td>next</td></tr></table>";
        assert_eq!(
            table_from_html(html),
            Some(rows(&[&["outerinner", "next"]]))
        );
    }

    #[test]
    fn styles_and_no_table_read_as_nothing() {
        assert_eq!(table_from_html("<p>Just words</p>"), None);
        assert_eq!(table_from_html("<tablet>not one</tablet>"), None);
        assert_eq!(
            table_from_html("<style>td{color:red}</style><table></table>"),
            None
        );
    }

    /// What comes before the first table — a cell of layout, a tag that only starts like
    /// `table` — is not read.
    #[test]
    fn reading_starts_at_the_first_table() {
        let html = "<td>before</td><tablet><td>no</td></tablet>\
            <table><tr><td>x</td></tr></table>";
        assert_eq!(table_from_html(html), Some(rows(&[&["x"]])));
    }

    /// Between and inside cells: a comment, text after a cell's end and a script are not a
    /// cell's text; `&apos;` is.
    #[test]
    fn only_a_cells_own_text_is_read() {
        let html = "<table><tr><td>a<!-- zz -->b</td>stray<td>c<script>x<y</script>d&apos;</td>\
            </tr></table>";
        assert_eq!(table_from_html(html), Some(rows(&[&["ab", "c\nd'"]])));
    }

    #[test]
    fn a_line_break_goes_between_lines_only() {
        let html = table_to_html(&rows(&[&["a\nb"]]));
        assert!(html.contains("<td>a<br>b</td>"), "{html}");
    }

    #[test]
    fn a_written_table_reads_back() {
        let cells = rows(&[&["Region", "a < b & \"c\""], &["two\nlines", ""]]);
        let html = table_to_html(&cells);
        assert!(html.contains("<meta charset=\"utf-8\">"));
        assert_eq!(table_from_html(&html), Some(cells));
    }
}
