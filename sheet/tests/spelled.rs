// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What is made of a formula's text, held whole: `tests/data/spelled/typed.txt` as a formula bar
//! takes them and `stored.txt` as a file holds them, one to a line, each with what is read in it
//! in the `.told` beside it.
//!
//! A reading that is meant to change: read the file the failing test writes under `target/`, then
//! copy it over the old one.

use std::fmt::Write as _;
use std::path::Path;

use grind_sheet::formula::parse::{Shape, intro, parse};
use grind_sheet::formula::{assist, check, display, friendly};

fn held(name: &str, tell: impl Fn(&str, &mut String)) {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/spelled");
    let mut told = String::new();
    for formula in std::fs::read_to_string(data.join(name)).unwrap().lines() {
        writeln!(told, "{formula}").unwrap();
        tell(formula, &mut told);
    }
    let path = data.join(name).with_extension("told");
    if std::fs::read_to_string(&path).unwrap_or_default() != told {
        let new = Path::new(env!("CARGO_TARGET_TMPDIR")).join(path.file_name().unwrap());
        std::fs::write(&new, told).unwrap();
        panic!("{} against {}", path.display(), new.display());
    }
}

/// `name  answer`, an answer of several lines indented under its first.
fn line(told: &mut String, name: &str, answer: &str) {
    let answer = answer.replace('\n', "\n              ");
    writeln!(told, "    {name:<8}  {answer}").unwrap();
}

/// Every node's own text, a node's children in brackets behind it.
fn nodes(text: &str, shape: &Shape) -> String {
    let own = &text[shape.range.clone()];
    if shape.children.is_empty() {
        return format!("‹{own}›");
    }
    let children: Vec<String> = shape.children.iter().map(|c| nodes(text, c)).collect();
    format!("‹{own}›[{}]", children.join(" "))
}

/// The calls the caret is in along the text, `|` where the answer changes.
fn calls(text: &str) -> String {
    let mut out = String::new();
    let mut last = None;
    for at in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
        let call = assist::call_at(text, at);
        if call != last {
            let said = call.as_ref().map_or_else(
                || "none".to_owned(),
                |(name, argument)| {
                    let part = assist::part_for(name, *argument);
                    format!("{name} {argument} (part {part})")
                },
            );
            write!(
                out,
                "{}{at}: {said}",
                if out.is_empty() { "" } else { ", " }
            )
            .unwrap();
            last = call;
        }
    }
    out
}

/// Where a reference may be pointed at.
fn pointable(text: &str) -> String {
    let at = (0..=text.len()).filter(|at| text.is_char_boundary(*at));
    let at = at.filter(|at| assist::ref_eligible(text, *at));
    at.map(|at| at.to_string()).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_typed_formula_reads_as_it_did() {
    held("typed.txt", |typed, told| {
        match display::to_input(typed) {
            Ok(input) => {
                line(told, "reads", &input);
                if let Err(refused) = check(&input, |name| name == "known") {
                    line(told, "refused", &refused);
                }
                if let Ok(back) = display::to_display(&input)
                    && back != typed
                {
                    line(told, "shown", &back);
                }
            }
            Err(error) => line(told, "refused", &error.to_string()),
        }
        let spans: Vec<String> = display::spans(typed)
            .into_iter()
            .map(|span| format!("{:?} ‹{}›", span.kind, &typed[span.range]))
            .collect();
        line(told, "coloured", &spans.join(", "));
        if let Ok((_, shape)) = display::parse_display(typed) {
            line(told, "nodes", &nodes(typed, &shape));
        }
        for width in [12, 40] {
            if let Ok(pretty) = display::pretty(typed, width)
                && pretty.contains('\n')
            {
                line(told, &format!("in {width}"), &pretty);
            }
        }
        let calls = calls(typed);
        if !calls.is_empty() {
            line(told, "in call", &calls);
        }
        line(told, "point at", &pointable(typed));
    });
}

#[test]
fn a_stored_formula_reads_as_it_did() {
    held("stored.txt", |stored, told| {
        line(told, "intro", &format!("‹{}›", intro(stored)));
        match parse(stored) {
            Ok(expr) => {
                line(told, "reads", &expr.to_string());
                line(told, "shown", &display::to_display(stored).unwrap());
                line(told, "friendly", &friendly::explain(stored).unwrap());
                let inline = friendly::explain_inline(stored).unwrap();
                if inline != friendly::explain(stored).unwrap() {
                    line(told, "in line", &inline);
                }
            }
            Err(error) => line(told, "refused", &error.to_string()),
        }
        if let Err(refused) = check(stored, |name| name == "known") {
            line(told, "typed", &refused);
        }
    });
}
