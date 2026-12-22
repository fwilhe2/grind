// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a block of cells makes as a chart, held whole: each line of `tests/data/charted/asks.txt`
//! is a sheet of `tables.grind`, the cells asked about and, where given, how to read them. The
//! block, the chart and the data behind it are in `told.txt`.
//!
//! An answer that is meant to change: read the file the failing test writes under `target/`, then
//! copy it over the old one.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use grind_sheet::chart::{ChartData, Shape};
use grind_sheet::{App, a1};

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/charted")
        .join(name)
}

fn drawn(out: &mut String, data: &ChartData) {
    let _ = writeln!(
        out,
        "  {:?}{}{} over {:?}",
        data.kind,
        if data.stacked { " stacked" } else { "" },
        if data.reversed { " reversed" } else { "" },
        data.categories
    );
    for (n, (label, values)) in data.series.iter().enumerate() {
        let _ = writeln!(out, "    {label:?} {:?} {values:?}", data.series_kind(n));
    }
    if let Some((format, locale)) = &data.value_format {
        let _ = writeln!(out, "    ticks as {:?} {locale:?}", format.preset_params());
    }
}

fn told(app: &App, ask: &str) -> String {
    let mut out = format!("{ask}\n");
    let mut words = ask.split(' ');
    let place = format!(
        "{}.{}",
        words.next().expect("a sheet"),
        words.next().expect("cells")
    );
    let (sheet, start, end) =
        a1::resolve(app, &a1::parse(&place).expect("an address")).expect("a place");
    let said: Vec<_> = words.collect();
    let says = |word: &str| said.contains(&word);
    let shape = (!said.is_empty()).then(|| Shape {
        by_rows: says("rows"),
        header_row: says("header"),
        label_column: says("labels"),
        reversed: says("reversed"),
    });
    let guess = app
        .suggest_chart(sheet, start, end, shape)
        .expect("a guess");
    let shape = guess.shape;
    let _ = writeln!(
        out,
        "  {}:{}{}{}{}{}",
        a1::format(None, guess.start),
        a1::format(None, guess.end),
        if shape.by_rows { ", rows" } else { ", columns" },
        if shape.header_row { ", header" } else { "" },
        if shape.label_column { ", labels" } else { "" },
        if shape.reversed { ", reversed" } else { "" },
    );
    let spec = &guess.spec;
    if spec.series.is_empty() {
        let _ = writeln!(out, "  nothing to chart");
        return out;
    }
    let _ = writeln!(
        out,
        "  title {:?}, legend {:?}, categories {:?}, series {:?}",
        spec.title, spec.legend, spec.categories, spec.series
    );
    let (_, data) = app.preview_chart(sheet, spec, None).expect("a preview");
    drawn(&mut out, &data);
    out
}

#[test]
fn every_block_makes_the_chart_it_did() {
    let app = App::new();
    app.open_file(&data("tables.grind")).expect("opens");
    let asks = std::fs::read_to_string(data("asks.txt")).expect("readable");
    let ours: String = asks.lines().map(|ask| told(&app, ask)).collect();
    let held = data("told.txt");
    if std::fs::read_to_string(&held).unwrap_or_default() != ours {
        let new = Path::new(env!("CARGO_TARGET_TMPDIR")).join("charted.txt");
        std::fs::write(&new, &ours).expect("target is writable");
        panic!("{} against {}", held.display(), new.display());
    }
}
