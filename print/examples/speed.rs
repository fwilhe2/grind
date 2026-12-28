// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! How long the core takes over what a person waits for (`doc/speed.md`), as a Markdown table:
//!
//! ```sh
//! cargo run --release -p grind-print --example speed                 # documents made here
//! cargo run --release -p grind-print --example speed -- --check      # and fail past a limit
//! cargo run --release -p grind-print --example speed -- report.odt   # a text document of yours
//! ```
//!
//! With `GRIND_BIN` naming a built `grind`, its start is timed too.

use std::fmt::Write;
use std::hint::black_box;
use std::process::ExitCode;
use std::time::Instant;

use grind_print::text::{Options, typeset, typeset_after};
use grind_print::{Fonts, Typesetter, raster};
use grind_sheet::{Pos, RecalcMode};
use grind_text::Caret;

/// Screen pixels to a point.
const SCALE: f32 = 96.0 / 72.0;

/// One line of the table: what was done to which document, the least milliseconds it took, and
/// the most it may.
struct Timed {
    document: String,
    what: &'static str,
    took: f64,
    limit: f64,
}

struct Report {
    document: String,
    rows: Vec<Timed>,
}

impl Report {
    /// The least of `runs` goes of `work`: other programs only ever make one slower.
    fn time<T>(
        &mut self,
        what: &'static str,
        limit: f64,
        runs: usize,
        mut work: impl FnMut() -> T,
    ) {
        let took = (0..runs)
            .map(|_| {
                let started = Instant::now();
                let made = black_box(work());
                let took = started.elapsed().as_secs_f64() * 1e3;
                drop(made);
                took
            })
            .fold(f64::INFINITY, f64::min);
        self.rows.push(Timed {
            document: self.document.clone(),
            what,
            took,
            limit,
        });
    }
}

/// The limits of one document's rows, as the function that takes them names them.
type Limits<const N: usize> = [f64; N];

/// `rows` lines of an item, a day, four numbers and their sum, under a line adding the sums up.
fn workbook(rows: u32) -> String {
    let mut table = String::new();
    let _ = write!(
        table,
        r#"<table:table-row><table:table-cell table:formula="of:=SUM([.G2:.G{}])" office:value-type="float" office:value="0"/></table:table-row>"#,
        rows + 1
    );
    for row in 0..rows {
        let at = row + 2;
        let _ = write!(
            table,
            r#"<table:table-row><table:table-cell office:value-type="string"><text:p>Item {row}</text:p></table:table-cell><table:table-cell office:value-type="date" office:date-value="2026-{:02}-{:02}"/>"#,
            row % 12 + 1,
            row % 28 + 1
        );
        for col in 0..4 {
            let _ = write!(
                table,
                r#"<table:table-cell office:value-type="float" office:value="{}"/>"#,
                (row * 7 + col * 13) % 1000
            );
        }
        let _ = write!(
            table,
            r#"<table:table-cell table:formula="of:=SUM([.C{at}:.F{at}])" office:value-type="float" office:value="0"/></table:table-row>"#
        );
    }
    document(
        "spreadsheet",
        &format!(r#"<table:table table:name="Sheet1">{table}</table:table>"#),
    )
}

/// `sections` headings, each over a list and four paragraphs: about one page. No two paragraphs
/// are the same, or what is kept from one would answer for the rest.
fn report(sections: usize) -> String {
    const WORDS: [&str; 24] = [
        "the",
        "posters",
        "went",
        "up",
        "in",
        "branch",
        "libraries",
        "at",
        "start",
        "of",
        "month",
        "and",
        "first",
        "replies",
        "came",
        "back",
        "within",
        "a",
        "week",
        "from",
        "every",
        "district",
        "but",
        "one",
    ];
    // A linear congruential generator, so that every run sets the same text.
    let mut state = 1u64;
    let mut word = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        WORDS[(state >> 33) as usize % WORDS.len()]
    };
    let mut words = |count: usize| (0..count).map(|_| word()).collect::<Vec<_>>().join(" ");
    let mut body = String::new();
    for section in 1..=sections {
        let _ = write!(
            body,
            r#"<text:h text:outline-level="1">Section {section}</text:h>"#
        );
        for _ in 0..4 {
            let _ = write!(body, "<text:p>{}.</text:p>", words(100));
        }
        body.push_str("<text:list>");
        for _ in 0..3 {
            let _ = write!(
                body,
                "<text:list-item><text:p>{}</text:p></text:list-item>",
                words(6)
            );
        }
        body.push_str("</text:list>");
    }
    document("text", &body)
}

fn document(kind: &str, body: &str) -> String {
    const NS: &str = "urn:oasis:names:tc:opendocument:xmlns";
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document xmlns:office="{NS}:office:1.0" xmlns:table="{NS}:table:1.0" xmlns:text="{NS}:text:1.0" xmlns:of="{NS}:of:1.2" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.{kind}"><office:body><office:{kind}>{body}</office:{kind}></office:body></office:document>"#
    )
}

fn sheet(rows: u32, limits: Limits<8>) -> Vec<Timed> {
    let source = workbook(rows).into_bytes();
    let mut report = Report {
        document: format!("{rows} rows, {} formulas", rows + 1),
        rows: Vec::new(),
    };
    let [open, letter, plain, formula, screen, undo, save, one] = limits;
    let app = grind_sheet::App::new();
    report.time("open", open, 3, || {
        app.open_bytes("speed.fods", &source).unwrap();
    });
    app.recalc().unwrap();
    let middle = rows / 2;
    let mut typed = 0;
    report.time("type a number two sums use", letter, 5, || {
        typed += 1;
        app.enter(
            0,
            Pos::new(middle, 2),
            &typed.to_string(),
            RecalcMode::Document,
        )
        .unwrap()
    });
    report.time("undo it", undo, 5, || assert!(app.undo()));
    report.time("type a word no formula uses", plain, 5, || {
        typed += 1;
        app.enter(
            0,
            Pos::new(middle, 0),
            &format!("word {typed}"),
            RecalcMode::Document,
        )
        .unwrap()
    });
    report.time("type a sum of a whole column", formula, 5, || {
        app.enter(
            0,
            Pos::new(middle, 9),
            "=SUM([.G:.G])",
            RecalcMode::Document,
        )
        .unwrap()
    });
    let mut from = middle;
    report.time("read the next screen, 50 rows", screen, 20, || {
        from = (from + 50) % rows.max(51);
        app.get_viewport(0, from..from + 50, 0..20).unwrap()
    });
    // The file above has a wrong value in every formula, so this writes every row anew.
    let mut file = Vec::new();
    report.time("save, every value changed", save, 3, || {
        file = app.save_bytes(grind_sheet::Form::Flat).unwrap();
    });
    app.open_bytes("speed.fods", &file).unwrap();
    app.enter(0, Pos::new(middle, 2), "5", RecalcMode::Document)
        .unwrap();
    report.time("save after one edit", one, 3, || {
        app.save_bytes(grind_sheet::Form::Flat).unwrap()
    });
    report.rows
}

fn text(app: &grind_text::App, open: Option<(f64, &[u8])>, limits: Limits<6>) -> Vec<Timed> {
    let [set, letter, heading, first, again, save] = limits;
    let setter = Typesetter::new(Fonts::bundled());
    let options = Options::default();
    let mut pages = typeset(app, &setter, &options);
    let mut report = Report {
        document: format!("{} pages, {} blocks", pages.pages.len(), app.block_count()),
        rows: Vec::new(),
    };
    if let Some((limit, source)) = open {
        report.time("open", limit, 3, || {
            app.open_bytes("speed.fodt", source).unwrap();
        });
    }
    report.time("set every page", set, 3, || {
        typeset(app, &Typesetter::new(Fonts::bundled()), &options)
    });
    let shown = |index: usize| app.get_viewport(index..index + 1);
    let near = |heading: bool| {
        let middle = app.block_count() / 2;
        (middle..app.block_count()).chain(0..middle).find(|&index| {
            shown(index).get(index).is_some_and(|view| {
                matches!(view.kind, grind_text::BlockKind::Heading { .. }) == heading
                    && grind_text::caret::block_len(app, index) > 0
            })
        })
    };
    for (what, limit, block) in [
        ("type a letter in a paragraph", letter, near(false)),
        ("type a letter in a heading", heading, near(true)),
    ] {
        let Some(block) = block else { continue };
        report.time(what, limit, 5, || {
            app.insert_text(Caret { block, offset: 1 }, "a").unwrap();
            pages = typeset_after(app, &setter, &options, Some(&pages));
        });
    }
    let page = &pages.pages[pages.pages.len() / 2];
    report.time("draw a page, the first time", first, 3, || {
        raster::render(page, setter.fonts(), SCALE)
    });
    let mut kept = raster::Rasteriser::default();
    let _ = kept.render(page, setter.fonts(), SCALE);
    report.time("draw a page again", again, 5, || {
        kept.render(page, setter.fonts(), SCALE)
    });
    report.time("save", save, 3, || {
        app.save_bytes(grind_text::Form::Flat).unwrap()
    });
    report.rows
}

fn written(sections: usize, open: f64, limits: Limits<6>) -> Vec<Timed> {
    let source = report(sections).into_bytes();
    let app = grind_text::App::new();
    app.open_bytes("speed.fodt", &source).unwrap();
    text(&app, Some((open, &source)), limits)
}

fn started(limit: f64) -> Vec<Timed> {
    let Some(grind) = std::env::var_os("GRIND_BIN") else {
        return Vec::new();
    };
    let mut report = Report {
        document: "none".to_owned(),
        rows: Vec::new(),
    };
    report.time("start `grind` and end", limit, 20, || {
        std::process::Command::new(&grind)
            .arg("--version")
            .output()
            .unwrap()
    });
    report.rows
}

fn main() -> ExitCode {
    let argument = std::env::args().nth(1);
    let check = argument.as_deref() == Some("--check");
    let rows = match argument.filter(|_| !check) {
        Some(path) => {
            let app = grind_text::App::new();
            if let Err(error) = app.open_file(path.as_ref()) {
                eprintln!("{path}: {error}");
                return ExitCode::FAILURE;
            }
            text(&app, None, [f64::INFINITY; 6])
        }
        // Milliseconds, each at least five times what CI's runner took (`doc/speed.md`).
        None => [
            started(15.0),
            sheet(100, [3.0, 1.0, 1.0, 1.0, 1.0, 1.0, 12.0, 12.0]),
            sheet(50_000, [1300.0, 11.0, 1.0, 20.0, 1.0, 1.0, 6000.0, 6000.0]),
            written(3, 1.0, [6.0, 1.0, 1.0, 16.0, 5.0, 1.0]),
            written(300, 15.0, [650.0, 3.0, 50.0, 18.0, 5.0, 35.0]),
        ]
        .into_iter()
        .flatten()
        .collect(),
    };
    println!("| Document | What | Took, ms | Limit, ms |\n|---|---|--:|--:|");
    let mut slow = 0;
    for Timed {
        document,
        what,
        took,
        limit,
    } in rows
    {
        let over = took > limit;
        slow += usize::from(over);
        let mark = if over { " **too slow**" } else { "" };
        println!("| {document} | {what} | {took:.3}{mark} | {limit} |");
    }
    if check && slow > 0 {
        eprintln!("{slow} past the limit");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
