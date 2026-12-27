// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Comments on cells (`doc/xlsx-format.md` §4.17) onto the model's `Comment`. A worksheet's
//! comments part says who and what, its VML drawing whether one stays shown, and a thread's own
//! part — which Excel only stands in for in the first — who, what and when. A thread is its first
//! text: each reply, and a comment on no cell or under another on the same one, is a
//! `Dropped::Comment`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use grind_sheet::{Comment, Pos, Sheet};

use crate::address;
use crate::names::{Ns, RelType, Seen};
use crate::package::Package;
use crate::report::{Dropped, Report};
use crate::strings;
use crate::xml::{Handled, Reader, Spreadsheet as _};

/// The people a workbook's threads name, by id.
pub(crate) type Persons = HashMap<String, String>;

/// The persons part of the workbook part `workbook`.
pub(crate) fn persons(package: &mut Package, workbook: &str, seen: &mut Seen) -> Persons {
    let mut out = Persons::new();
    let Some(bytes) = package
        .rel_of(workbook, RelType::Person, seen)
        .and_then(|rel| package.part(&rel.target))
    else {
        return out;
    };
    let mut reader = Reader::new(&bytes);
    if !matches!(reader.root(), Ok(Some(_))) {
        return out;
    }
    let _ = reader.children(|_, name, attrs| {
        if name.local == "person"
            && let (Some(id), Some(who)) = (attrs.plain("id"), attrs.plain("displayName"))
        {
            out.insert(id.to_owned(), who.to_owned());
        }
        Ok(Handled::No)
    });
    out
}

/// Read every comment of the worksheet `sheet_part` into `sheet`.
pub(crate) fn read(
    package: &mut Package,
    sheet_part: &str,
    persons: &Persons,
    sheet: &mut Sheet,
    report: &mut Report,
    seen: &mut Seen,
) {
    let mut hidden = HashSet::new();
    let (mut comments, mut threads) = (Vec::new(), Vec::new());
    for rel in package.rels(sheet_part, seen) {
        let part = match rel.kind {
            RelType::Comments | RelType::ThreadedComment | RelType::VmlDrawing if !rel.external => {
                package.part(&rel.target)
            }
            _ => None,
        };
        let Some(bytes) = part else { continue };
        match rel.kind {
            RelType::Comments => comments.extend(notes(&bytes, report)),
            RelType::ThreadedComment => threads.extend(threaded(&bytes, persons, report)),
            _ => hidden.extend(hidden_notes(&bytes)),
        }
    }
    let mut placed = HashSet::new();
    let mut threads_begun = HashSet::new();
    // The threads last: a thread's first text is on its cell instead of the stand-in there.
    let notes = comments
        .into_iter()
        .map(|(at, comment)| (at, comment, false));
    let threads = threads.into_iter().map(|(at, comment)| (at, comment, true));
    for (at, comment, thread) in notes.chain(threads) {
        let (Some(at), Some(comment)) = (at, comment) else {
            report.drop_one(Dropped::Comment);
            continue;
        };
        // One that says nothing is no comment.
        if comment.text.is_empty() {
            continue;
        }
        let again = if thread {
            !threads_begun.insert(at)
        } else {
            !placed.insert(at)
        };
        if again {
            report.drop_one(Dropped::Comment);
        }
        let shown = !hidden.contains(&at);
        sheet.set_comment(at, Some(Arc::new(Comment { shown, ..comment })));
    }
}

/// A comment and the cell it is on: no cell for an address that is none, no comment for a reply.
type Found = (Option<Pos>, Option<Comment>);

/// The `<comment>`s of a comments part.
fn notes(bytes: &[u8], report: &mut Report) -> Vec<Found> {
    let mut out = Vec::new();
    let mut authors: Vec<String> = Vec::new();
    let mut reader = Reader::new(bytes);
    if !matches!(reader.root(), Ok(Some((ref root, _))) if root.is("comments")) {
        return out;
    }
    let read = reader.children(|reader, name, _| {
        if name.is("authors") {
            reader.children(|reader, name, _| {
                if !name.is("author") {
                    return Ok(Handled::No);
                }
                authors.push(strings::unescape(&reader.text()?));
                Ok(Handled::Yes)
            })?;
            return Ok(Handled::Yes);
        }
        if !name.is("commentList") {
            return Ok(Handled::No);
        }
        reader.children(|reader, name, attrs| {
            if !name.is("comment") {
                return Ok(Handled::No);
            }
            let at = attrs.plain("ref").and_then(address::cell);
            let author = attrs
                .plain("authorId")
                .and_then(|id| authors.get(id.parse::<usize>().ok()?))
                .filter(|author| !author.is_empty())
                .cloned();
            let mut text = String::new();
            reader.children(|reader, name, _| {
                if !name.is("text") {
                    return Ok(Handled::No);
                }
                text = strings::item(reader)?.text;
                Ok(Handled::Yes)
            })?;
            let comment = Comment {
                text: lines(&text),
                author,
                ..Comment::default()
            };
            out.push((at, Some(comment)));
            Ok(Handled::Yes)
        })?;
        Ok(Handled::Yes)
    });
    if read.is_err() {
        report.drop_one(Dropped::Damaged);
    }
    out
}

/// The `<threadedComment>`s of a thread's part.
fn threaded(bytes: &[u8], persons: &Persons, report: &mut Report) -> Vec<Found> {
    let mut out = Vec::new();
    let mut reader = Reader::new(bytes);
    if !matches!(reader.root(), Ok(Some(_))) {
        return out;
    }
    let read = reader.children(|reader, name, attrs| {
        if name.local != "threadedComment" {
            return Ok(Handled::No);
        }
        let at = attrs.plain("ref").and_then(address::cell);
        if attrs.plain("parentId").is_some() {
            out.push((at, None));
            return Ok(Handled::No);
        }
        let mut comment = Comment {
            author: attrs
                .plain("personId")
                .and_then(|id| persons.get(id))
                .filter(|who| !who.is_empty())
                .cloned(),
            date: attrs
                .plain("dT")
                .filter(|date| Comment::is_date(date))
                .map(str::to_owned),
            ..Comment::default()
        };
        reader.children(|reader, name, _| {
            if name.local != "text" {
                return Ok(Handled::No);
            }
            comment.text = lines(&reader.text()?);
            Ok(Handled::Yes)
        })?;
        out.push((at, Some(comment)));
        Ok(Handled::Yes)
    });
    if read.is_err() {
        report.drop_one(Dropped::Damaged);
    }
    out
}

/// A line per paragraph, however the line ends are spelled.
fn lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The cells whose comment a VML drawing hides until it is pointed at: a note's shape with
/// `visibility:hidden` in its style. The oracle goes by that alone and shows every other one.
fn hidden_notes(bytes: &[u8]) -> Vec<Pos> {
    let mut out = Vec::new();
    let mut reader = Reader::new(bytes);
    if !matches!(reader.root(), Ok(Some(_))) {
        return out;
    }
    let _ = reader.children(|reader, name, attrs| {
        if !(name.ns == Ns::Vml && name.local == "shape") {
            return Ok(Handled::No);
        }
        let hidden = attrs.plain("style").is_some_and(|style| {
            let mut said = style.split(';').filter_map(|one| one.split_once(':'));
            said.any(|(key, value)| key.trim() == "visibility" && value.trim() == "hidden")
        });
        let mut note = false;
        let (mut row, mut col) = (None, None);
        reader.children(|reader, name, attrs| {
            if !(name.ns == Ns::VmlExcel && name.local == "ClientData") {
                return Ok(Handled::No);
            }
            note = attrs.plain("ObjectType") == Some("Note");
            reader.children(|reader, name, _| {
                let number = match name.local.as_str() {
                    "Row" => &mut row,
                    "Column" => &mut col,
                    _ => return Ok(Handled::No),
                };
                *number = reader.text()?.trim().parse::<u32>().ok();
                Ok(Handled::Yes)
            })?;
            Ok(Handled::Yes)
        })?;
        if let (true, true, Some(row), Some(col)) = (hidden, note, row, col) {
            out.push(Pos::new(row, col));
        }
        Ok(Handled::Yes)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_that_breaks_off_keeps_its_first_comments_and_counts() {
        let xml = format!(
            r#"<comments xmlns="{}"><commentList><comment ref="A1"><text><t>kept</t></text></comment>
               <comment ref="A2"></oops></comments>"#,
            crate::names::MAIN_T
        );
        let mut report = Report::default();
        let found = notes(xml.as_bytes(), &mut report);
        assert_eq!(found[0].0, Some(Pos::new(0, 0)));
        assert_eq!(report.dropped.get(&Dropped::Damaged), Some(&1));
    }

    #[test]
    fn a_comment_is_its_author_and_its_runs_joined() {
        let xml = format!(
            r#"<comments xmlns="{}"><authors><author>Ana</author><author/></authors><commentList>
                 <comment ref="A1" authorId="0"><text><t>one</t></text></comment>
                 <comment ref="B2" authorId="1"><text><r><t>two&#13;&#10;</t></r><r><t>runs</t></r>
                   <rPh sb="0" eb="1"><t>x</t></rPh></text></comment>
                 <comment ref="nowhere" authorId="7"><text><t>lost</t></text></comment>
               </commentList></comments>"#,
            crate::names::MAIN_T
        );
        let of = |text: &str, author: Option<&str>| {
            Some(Comment {
                text: text.to_owned(),
                author: author.map(str::to_owned),
                ..Comment::default()
            })
        };
        assert_eq!(
            notes(xml.as_bytes(), &mut Report::default()),
            [
                (Some(Pos::new(0, 0)), of("one", Some("Ana"))),
                (Some(Pos::new(1, 1)), of("two\nruns", None)),
                (None, of("lost", None)),
            ]
        );
        assert_eq!(notes(b"<nonsense/>", &mut Report::default()), []);
    }

    #[test]
    fn a_thread_is_its_first_text_and_who_wrote_it_when() {
        let persons = Persons::from([("{P}".to_owned(), "Ana".to_owned())]);
        let xml = br#"<ThreadedComments xmlns="urn:x">
            <threadedComment ref="B2" dT="2026-03-04T05:06:07.12" personId="{P}" id="{1}"><text>first</text></threadedComment>
            <threadedComment ref="B2" dT="2026-03-05T05:06:07" personId="{Q}" id="{2}" parentId="{1}"><text>reply</text></threadedComment>
          </ThreadedComments>"#;
        let first = Comment {
            text: "first".to_owned(),
            author: Some("Ana".to_owned()),
            date: Some("2026-03-04T05:06:07.12".to_owned()),
            shown: false,
        };
        let at = Some(Pos::new(1, 1));
        assert_eq!(
            threaded(xml, &persons, &mut Report::default()),
            [(at, Some(first)), (at, None)]
        );
    }

    #[test]
    fn a_note_is_hidden_by_its_shapes_style() {
        let shape = |style: &str, kind: &str, row: u32| {
            format!(
                r#"<v:shape style="{style}"><x:ClientData ObjectType="{kind}"><x:Row>{row}</x:Row><x:Column>2</x:Column></x:ClientData></v:shape>"#
            )
        };
        let xml = format!(
            r#"<xml xmlns:v="{}" xmlns:x="{}">{}{}{}{}{}{}{}</xml>"#,
            crate::names::VML,
            crate::names::VML_EXCEL,
            shape("position:absolute; visibility: hidden", "Note", 0),
            shape("visibility:visible", "Note", 1),
            shape("position:absolute", "Note", 2),
            shape("visibility:hidden", "Checkbox", 3),
            // Neither a shape of the drawing's own nor what a shape is for.
            shape("visibility:hidden", "Note", 4).replace("v:shape", "v:group"),
            shape("visibility:hidden", "Note", 5).replace("v:shape", "x:shape"),
            shape("visibility:hidden", "Note", 6).replace("x:ClientData", "x:Other"),
        );
        assert_eq!(hidden_notes(xml.as_bytes()), [Pos::new(0, 2)]);
    }
}
