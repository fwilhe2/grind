// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every document of `tests/data/pages`, set: its pages written out as text and held to the file
//! beside it. Each was compared with LibreOffice's PDF of the same document when it was written.

use std::fmt::Write as _;
use std::sync::Arc;

use grind_text::{App, BlockKind, Caret};

use super::{Options, typeset, typeset_after};
use crate::Fonts;
use crate::metrics::Typesetter;
use crate::ops::{Document, Mark, Op, Rgb};

/// A length in points to a hundredth, without the zeros at its end.
fn n(value: f32) -> String {
    let rounded = (f64::from(value) * 100.0).round() / 100.0;
    format!("{}", rounded + 0.0)
}

fn color(Rgb(r, g, b): Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn mark(mark: Mark) -> String {
    match mark {
        Mark::Content(block) => format!("in {block}"),
        Mark::Label(block) => format!("label {block}"),
        Mark::Decoration => "decoration".into(),
    }
}

/// One thing drawn, on a line.
fn op(op: &Op, fonts: &Fonts) -> String {
    match op {
        Op::Text {
            x,
            y,
            face,
            size,
            glyphs,
            text,
            color: ink,
            mark: role,
        } => {
            let end = x + glyphs.iter().map(|glyph| glyph.x_advance).sum::<f32>();
            let face = fonts.face(*face);
            let face = format!(
                "{}{}{}",
                face.family,
                if face.bold { " bold" } else { "" },
                if face.italic { " italic" } else { "" }
            );
            format!(
                "text {}..{} {} {face} {} {} {} {text:?}",
                n(*x),
                n(end),
                n(*y),
                n(*size),
                color(*ink),
                mark(*role),
            )
        }
        Op::Rect {
            x,
            y,
            width,
            height,
            color: fill,
        } => format!(
            "rect {} {} {}x{} {}",
            n(*x),
            n(*y),
            n(*width),
            n(*height),
            color(*fill)
        ),
        Op::Line {
            from,
            to,
            width,
            color: ink,
        } => format!(
            "line {},{} {},{} {} {}",
            n(from.0),
            n(from.1),
            n(to.0),
            n(to.1),
            n(*width),
            color(*ink)
        ),
        Op::Link {
            x,
            y,
            width,
            height,
            href,
        } => format!(
            "link {} {} {}x{} {href}",
            n(*x),
            n(*y),
            n(*width),
            n(*height)
        ),
        Op::Image {
            x,
            y,
            width,
            height,
            mime,
            data: _,
            crop,
            mark: role,
            at,
        } => {
            let crop = crop.map(n).join(" ");
            let at = at.map_or(String::new(), |at| {
                format!(" at {}:{}", at.block, at.offset)
            });
            format!(
                "image {} {} {}x{} {mime} cut {crop} {}{at}",
                n(*x),
                n(*y),
                n(*width),
                n(*height),
                mark(*role)
            )
        }
        Op::Shade { .. } | Op::Clip { .. } | Op::Turn { .. } | Op::Restore => format!("{op:?}"),
    }
}

/// The document as text: its outline and structure, then each page's operations and the lines a caret can be on.
fn written(doc: &Document, fonts: &Fonts) -> String {
    let mut out = String::new();
    for heading in &doc.outline {
        let _ = writeln!(
            out,
            "outline {} {:?} page {} ({}) y {}",
            heading.level,
            heading.title,
            heading.page + 1,
            heading.shown,
            n(heading.y)
        );
    }
    for element in &doc.structure {
        let _ = writeln!(out, "{element:?}");
    }
    for (number, page) in doc.pages.iter().enumerate() {
        let ends = [page.start, page.end].map(|caret| {
            caret.map_or("-".into(), |caret| {
                format!("{}:{}", caret.block, caret.offset)
            })
        });
        let _ = writeln!(
            out,
            "\npage {} {}x{} {}",
            number + 1,
            n(page.width),
            n(page.height),
            ends.join("..")
        );
        for drawn in &page.ops {
            let _ = writeln!(out, "  {}", op(drawn, fonts));
        }
        for line in &page.lines {
            let xs = [line.xs.first(), line.xs.last()].map(|x| x.map_or("-".into(), |x| n(*x)));
            let _ = writeln!(
                out,
                "  caret {}:{}..{} x {} top {} height {} baseline {}{}",
                line.block,
                line.start,
                line.end,
                xs.join(".."),
                n(line.top),
                n(line.height),
                n(line.baseline),
                if line.last { " last" } else { "" }
            );
        }
    }
    out
}

#[test]
fn every_document_is_set_as_it_was() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let data = here.join("tests/data/pages");
    let new = here.join("../target/pages");
    std::fs::create_dir_all(&new).unwrap();
    let setter = Typesetter::new(Fonts::bundled());
    let mut names: Vec<_> = std::fs::read_dir(&data)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "fodt"))
        .collect();
    names.sort();
    assert!(names.len() >= 8, "{names:?}");
    let mut changed = Vec::new();
    for path in names {
        let app = App::new();
        app.open_file(&path).unwrap();
        let out = written(&typeset(&app, &setter, &Options::default()), setter.fonts());
        let stored = path.with_extension("out");
        if std::fs::read_to_string(&stored).unwrap_or_default() != out {
            let to = new.join(stored.file_name().unwrap());
            std::fs::write(&to, out).unwrap();
            changed.push(to);
        }
    }
    assert!(changed.is_empty(), "set differently: {changed:?}");
}

/// Numbers that look random and are the same on every run (xorshift).
struct Dice(u64);

impl Dice {
    /// A number below `sides`.
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).unwrap()
    }
}

/// One edit somewhere in the document, said in words; an edit the document refuses is `None`.
fn edit(app: &App, dice: &mut Dice) -> Option<String> {
    let count = app.block_count();
    let block = dice.roll(count);
    let len = grind_text::caret::block_len(app, block);
    let at = Caret {
        block,
        offset: dice.roll(len + 1),
    };
    let to = Caret {
        block,
        offset: (at.offset + 1 + dice.roll(60)).min(len),
    };
    let words = "and more words to push the rest along ".repeat(1 + dice.roll(4));
    let kinds = [
        BlockKind::Paragraph,
        BlockKind::bullet(1),
        BlockKind::Heading { level: 1 },
    ];
    let (what, done) = match dice.roll(12) {
        0..3 => ("a letter typed", app.insert_text(at, "x").ok()),
        3 => ("words typed", app.insert_text(at, &words).ok()),
        4 | 5 if to.offset > at.offset => ("text erased", app.erase(at, to).ok().map(drop)),
        6 => ("split", app.split_block(at).ok()),
        7 => ("joined", app.join_block(block).ok()),
        8 => (
            "inserted",
            app.insert(block, BlockKind::Paragraph, &words).ok(),
        ),
        9 => (
            "another kind",
            app.set_kind(block, kinds[dice.roll(kinds.len())].clone())
                .ok(),
        ),
        10 => {
            let styles = ["Standard", "Kept", "Break", "Join", "Again"];
            let style = styles[dice.roll(styles.len())].to_owned();
            (
                "another style",
                app.set_style(block..block + 1, Some(style)).ok().map(drop),
            )
        }
        11 => ("undone", app.undo().then_some(())),
        _ => return None,
    };
    done.map(|()| format!("{what} at {block}:{}", at.offset))
}

/// `rounds` edits to a document, the pages set from the pages before held after each to the pages
/// set from nothing. Answers how many edits needed only pages drawn again, how many a stretch of
/// pages cut again and how long those were together, how many the whole document, and how many
/// pages were drawn.
fn edited(name: &str, seed: u64, rounds: usize) -> [usize; 6] {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let setter = Typesetter::new(Fonts::bundled());
    let options = Options::default();
    let [
        mut touched,
        mut stretch,
        mut cut,
        mut read,
        mut whole,
        mut drawn,
    ] = [0; 6];
    let app = match name {
        "long" => long(),
        "numbered" => numbered(),
        _ => App::new(),
    };
    if app.block_count() == 1 {
        app.open_file(&here.join(format!("tests/data/pages/{name}.fodt")))
            .unwrap();
    }
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ seed);
    let mut before = typeset(&app, &setter, &options);
    for _ in 0..rounds {
        let Some(what) = edit(&app, &mut dice) else {
            continue;
        };
        let set = typeset_after(&app, &setter, &options, Some(&before));
        let fresh = typeset(&app, &setter, &options);
        assert_eq!(set.pages.len(), fresh.pages.len(), "{name} {seed}: {what}");
        for (page, (one, other)) in set.pages.iter().zip(&fresh.pages).enumerate() {
            let page = page + 1;
            assert!(one == other, "{name} {seed}: page {page} after {what}");
        }
        assert_eq!(set.outline, fresh.outline, "{name} {seed}: {what}");
        assert_eq!(set.structure, fresh.structure, "{name} {seed}: {what}");
        assert_eq!(set.keys, fresh.keys, "{name} {seed}: {what}");
        // What a setting took over from the one before it is still the same allocation.
        let (old, new) = (before.cut.as_ref().unwrap(), set.cut.as_ref().unwrap());
        assert_eq!(new.revision, app.revision(), "{name} {seed}: {what}");
        if Arc::ptr_eq(&old.pages, &new.pages) {
            touched += 1;
        } else if Arc::ptr_eq(&old.numbering, &new.numbering) {
            stretch += 1;
            cut += new.fresh;
            read += new.read;
        } else {
            whole += 1;
        }
        drawn += (set.pages.iter())
            .filter(|page| !before.pages.iter().any(|old| Arc::ptr_eq(old, page)))
            .count();
        before = set;
    }
    [touched, stretch, cut, read, whole, drawn]
}

/// Short paragraphs, page after page, so that a line more is felt a long way on: some pages open
/// again where they did within a few blocks, some only at the end.
fn long() -> App {
    let app = App::new();
    for at in 0..420 {
        let text = format!("Paragraph {at}");
        app.insert(at, BlockKind::Paragraph, &text).unwrap();
    }
    for at in (30..420).step_by(90) {
        app.insert_table(at, 3, 2, None).unwrap();
    }
    app
}

/// Headings, one list that counts on through the whole document and items of no list style, all
/// over many pages: an edit to one can renumber what stands pages on.
fn numbered() -> App {
    let level = |name: &str, prefix: &str| {
        format!(
            r#"<text:{name} text:level="1" style:num-format="1" style:num-suffix="{prefix}"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="space" fo:margin-left="1cm" fo:text-indent="-1cm"/></style:list-level-properties></text:{name}>"#
        )
    };
    let styles = format!(
        r#"<text:outline-style style:name="Outline">{}</text:outline-style><text:list-style style:name="Num">{}</text:list-style>"#,
        level("outline-level-style", "."),
        level("list-level-style-number", ")"),
    );
    let body: String = (0..300)
        .map(|at| match at % 6 {
            0 if at % 30 == 0 => format!(r#"<text:h text:outline-level="1">Part {at}</text:h>"#),
            1 | 4 => format!(
                r#"<text:list text:style-name="Num" text:continue-numbering="true"><text:list-item><text:p>Item {at}</text:p></text:list-item></text:list>"#
            ),
            3 => format!("<text:list><text:list-item><text:p>Point {at}</text:p></text:list-item></text:list>"),
            _ => format!("<text:p>Paragraph {at}</text:p>"),
        })
        .collect();
    super::tests::styled(&styles, &body)
}

/// However a document was edited, it is set as if it were new, and with no more work than it
/// took when `edits.txt` was written: a setting that gives up too soon is slow and shows
/// nowhere else.
#[test]
fn a_document_edited_is_set_as_if_it_were_new() {
    let documents = [
        ("flow", 50),
        ("tables", 10),
        ("boxes", 10),
        ("notes", 10),
        ("long", 25),
        ("numbered", 25),
    ];
    let mut out = String::new();
    std::thread::scope(|scope| {
        let runs = documents.map(|(name, rounds)| {
            [1, 2, 3, 4].map(|seed| scope.spawn(move || edited(name, seed, rounds)))
        });
        for ((name, _), runs) in documents.into_iter().zip(runs) {
            let runs = runs.map(|run| run.join().expect("the pages agree"));
            let [touched, stretch, cut, read, whole, drawn] =
                std::array::from_fn(|at| runs.iter().map(|run| run[at]).sum::<usize>());
            let _ = writeln!(
                out,
                "{name}: {touched} touched up, {stretch} cut again in part ({cut} pages, {read} blocks read), {whole} set whole; {drawn} pages drawn"
            );
        }
    });
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::write(here.join("../target/edits.txt"), &out).unwrap();
    let stored = std::fs::read_to_string(here.join("tests/data/pages/edits.txt"));
    assert_eq!(out, stored.unwrap_or_default());
}
