// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The CLI, exercised by running it. Nothing here links the core — the point is to test the
//! binary a user or an agent actually invokes, including its exit codes and which stream
//! each kind of output lands on.
//!
//! No test-harness crates: a sandbox directory and `Command` are enough, and a dev
//! dependency that only saves a few lines is one more thing to keep current.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A temporary directory that removes itself, so a failing test leaves no litter.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "grind-cli-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("sandbox");
        Sandbox(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run `grind` with exactly these arguments — for the suite-level verbs, which sit at the top
/// level and take no application name.
fn grind(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_grind"))
        .args(args)
        // A developer's own settings or LANG must not leak into a test that asserts
        // specific separators — every test spawns through here, so this is the one place
        // that needs to say so.
        .env("GRIND_LOCALE", "none")
        .env("GRIND_LANGUAGE", "en")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("HOME")
        .output()
        .expect("the binary runs")
}

/// Run `grind sheet …` — the spreadsheet application. Most of this file wants this one, so it
/// prepends the app name rather than making every call site spell it.
fn sheet(args: &[&str]) -> Output {
    let mut argv = vec!["sheet"];
    argv.extend_from_slice(args);
    grind(&argv)
}

/// Run `grind sheet …`, require success, return stdout.
fn ok(args: &[&str]) -> String {
    succeeds(sheet(args), args)
}

/// The same for a suite-level verb — `grind info`, `grind convert` — which takes no
/// application name because it works out the kind from the file.
fn ok_top(args: &[&str]) -> String {
    succeeds(grind(args), args)
}

fn succeeds(output: Output, args: &[&str]) -> String {
    assert!(
        output.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf-8")
}

fn s(path: &Path) -> String {
    path.display().to_string()
}

/// One field of a JSON object, without a JSON parser — enough to assert on the two fields
/// that matter and nothing more.
fn field<'a>(json: &'a str, name: &str) -> &'a str {
    let key = format!("\"{name}\":");
    let rest = json.split(&key).nth(1).unwrap_or_else(|| {
        panic!("no field {name} in {json}");
    });
    let end = rest.find([',', '}']).expect("a field ends somewhere");
    rest[..end].trim_matches('"')
}

#[test]
fn a_new_document_has_one_empty_sheet() {
    let dir = Sandbox::new("new");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    assert!(file.exists());

    let json = ok_top(&["--format", "json", "info", &s(&file)]);
    assert_eq!(field(&json, "name"), "Sheet1");
    assert_eq!(field(&json, "rows"), "0");
    assert_eq!(field(&json, "cols"), "0");
}

/// `--from` begins with a starter, worked out and spelt in the new document's locale; one of the
/// other kind is refused with the ones there are.
#[test]
fn a_new_document_can_start_from_a_starter() {
    let dir = Sandbox::new("new-from");
    let book = s(&dir.path("budget.ods"));
    ok(&["new", &book, "--from", "budget", "--locale", "de-DE"]);
    let view = ok(&["view", &book]);
    assert!(view.contains("Left over\t535,00\t548,00\t13,00"), "{view}");

    let letter = s(&dir.path("letter.fodt"));
    succeeds(grind(&["text", "new", &letter, "--from", "letter"]), &[]);
    let text = succeeds(grind(&["text", "view", &letter]), &[]);
    assert!(text.starts_with("Your Name"), "{text}");

    let refused = sheet(&["new", &s(&dir.path("x.ods")), "--from", "letter"]);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("expected budget or shared-expenses"),
        "{said}"
    );
}

#[test]
fn inspect_says_what_a_selection_is_and_what_can_be_done_with_it() {
    let dir = Sandbox::new("inspect");
    let file = s(&dir.path("book.fods"));
    ok(&["new", &file]);
    for (cell, value) in [
        ("A1", "Item"),
        ("B1", "Cost"),
        ("B2", "3"),
        ("B3", "=[.B2]*2"),
    ] {
        ok(&["set", &file, cell, value]);
    }
    let range = ok(&["inspect", &file, "A1:B3"]);
    for line in [
        "subject\trange",
        "size\t2 × 3",
        "sum\t9",
        "formulas\t1",
        "bold\toff",
    ] {
        assert!(range.lines().any(|l| l == line), "{line}: {range}");
    }
    assert!(range.contains("insert-chart"), "{range}");
    let column = ok(&["inspect", &file, "B:B"]);
    assert!(column.starts_with("subject\tcolumns\n"), "{column}");
    assert!(column.contains("hide-columns"), "{column}");
    ok(&["chart-add", &file, "--from", "A1:B3", "--type", "line"]);
    let chart = ok(&["inspect", &file, "--chart", "0"]);
    assert!(chart.contains("kind\tline\n"), "{chart}");
    assert!(chart.contains("change-to-bar"), "{chart}");
    assert!(!sheet(&["inspect", &file, "--chart", "1"]).status.success());
}

#[test]
fn a_picture_is_what_its_bytes_say_and_not_its_name() {
    let dir = std::env::temp_dir().join(format!("grind-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let (doc, json, svg) = (path("d.fodt"), path("data.png"), path("drawing.dat"));
    std::fs::write(&json, "{}").unwrap();
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    ok_top(&["text", "new", &doc]);
    let image = |from: &str, more: &[&str]| {
        grind(&[&["text", "image", &doc, "p1", "--from", from], more].concat())
    };
    let refused = image(&json, &[]);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("not a picture"), "{said}");
    assert!(image(&svg, &[]).status.success());
    assert!(image(&json, &["--mime", "image/jxl"]).status.success());
    let written = std::fs::read_to_string(&doc).unwrap();
    assert!(written.contains("image/svg+xml") && written.contains("image/jxl"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_picture_beside_a_markdown_file_is_linked_and_not_copied() {
    let dir = Sandbox::new("markdown-picture");
    let (notes, picture) = (dir.path("notes.md"), dir.path("images/a.png"));
    std::fs::create_dir_all(picture.parent().unwrap()).unwrap();
    std::fs::write(&notes, "One\n\nTwo\n").unwrap();
    std::fs::write(&picture, b"\x89PNG\r\n\x1a\n").unwrap();
    // Both as they are typed in the file's own folder.
    let run = Command::new(env!("CARGO_BIN_EXE_grind"))
        .current_dir(notes.parent().unwrap())
        .args([
            "text",
            "image",
            "notes.md",
            "p2+3",
            "--from",
            "images/a.png",
        ])
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let written = std::fs::read_to_string(&notes).unwrap();
    assert_eq!(written, "One\n\nTwo![](images/a.png)\n");
    assert!(!dir.path("notes.images").exists());
}

#[test]
fn a_chart_is_scaled_and_saved_as_a_picture() {
    let dir = Sandbox::new("chart-export");
    let file = s(&dir.path("book.fods"));
    ok(&["new", &file]);
    for (cell, value) in [("A1", "Jan"), ("A2", "Feb"), ("B1", "-3"), ("B2", "97")] {
        ok(&["set", &file, "--", cell, value]);
    }
    ok(&[
        "chart-add",
        &file,
        "--from",
        "A1:B2",
        "--y-min",
        "-5",
        "--y-log",
        "true",
    ]);
    let listed = ok(&["chart-list", &file]);
    assert!(listed.contains("from -5, logarithmic"), "{listed}");
    ok(&[
        "chart-edit",
        &file,
        "0",
        "--y-min",
        "auto",
        "--y-max",
        "100",
        "--y-log",
        "false",
    ]);
    let listed = ok(&["chart-list", &file]);
    assert!(listed.trim_end().ends_with("to 100"), "{listed}");
    assert!(
        !sheet(&["chart-edit", &file, "0", "--y-min", "low"])
            .status
            .success()
    );

    let svg = dir.path("chart.svg");
    ok(&["chart-export", &file, "0", &s(&svg)]);
    let drawn = std::fs::read_to_string(&svg).unwrap();
    assert!(drawn.starts_with("<svg ") && drawn.contains(">Jan</text>"));
    let png = dir.path("chart.png");
    ok(&["chart-export", &file, "0", &s(&png)]);
    assert!(std::fs::read(&png).unwrap().starts_with(b"\x89PNG"));
    let gif = dir.path("chart.gif");
    let refused = sheet(&["chart-export", &file, "0", &s(&gif)]);
    assert!(!refused.status.success() && !gif.exists());
    assert!(String::from_utf8_lossy(&refused.stderr).contains(".svg or .png"));
}

#[test]
fn dependencies_lists_what_a_cell_reads_and_what_reads_it() {
    let dir = Sandbox::new("dependencies");
    let file = s(&dir.path("book.fods"));
    ok(&["new", &file]);
    for (cell, value) in [
        ("A1", "2"),
        ("A2", "=[.A1]*3"),
        ("A3", "=SUM([.A1:.A2])"),
        ("B1", "=[.B1]+1"),
    ] {
        ok(&["set", &file, cell, value]);
    }
    ok(&["recalc", &file]);
    let input = ok(&["dependencies", &file, "A1", "--depth", "2"]);
    assert_eq!(
        input,
        "reads\nread by\n  Sheet1.A2\t6\n    Sheet1.A3\t8\n  Sheet1.A3\t8\n"
    );
    let total = ok(&["dependencies", &file, "A3"]);
    assert_eq!(total, "reads\n  Sheet1.A1:A2\nread by\n");
    let itself = ok(&["dependencies", &file, "B1"]);
    assert!(itself.contains("  Sheet1.B1\t"), "{itself}");
    assert!(itself.contains("(cycle)"), "{itself}");
    ok(&["set", &file, "C1", "=[.A1]+[Nope.A1]"]);
    let broken = ok(&["dependencies", &file, "C1"]);
    assert_eq!(
        broken,
        "reads\n  Sheet1.A1\t2\n  Nope.A1\t(refers to nothing)\nread by\n"
    );

    let json = ok_top(&[
        "--format",
        "json",
        "sheet",
        "dependencies",
        &file,
        "A3",
        "--depth",
        "3",
    ]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["reads"][0]["address"], "Sheet1.A1:A2");
    assert_eq!(json["reads"][0]["next"][0]["address"], "Sheet1.A2");
    assert_eq!(json["reads"][0]["next"][0]["next"][0]["value"], "2");
    assert!(!sheet(&["dependencies", &file, "A1:A2"]).status.success());

    ok(&["rule", &file, "A1:A2", "[.A1]>1", "--background", "green"]);
    ok(&["chart-add", &file, "--from", "A1:A2", "--type", "bar"]);
    let drawn = ok(&["dependencies", &file, "A2"]);
    assert!(
        drawn.ends_with("  conditional format 1 on Sheet1\n  chart 0 on Sheet1\n"),
        "{drawn}"
    );
}

#[test]
fn each_column_gets_data_bars_of_its_own() {
    let dir = Sandbox::new("bars-by-column");
    let file = s(&dir.path("book.fods"));
    ok(&["new", &file]);
    let cells = [
        "B1", "Price", "C1", "Sold", "B2", "4", "C2", "30", "B3", "2", "C3", "80",
    ];
    for cell in cells.chunks(2) {
        ok(&["set", &file, cell[0], cell[1]]);
    }
    ok(&["set", &file, "C4", "=SUM([.C2:.C3])"]);
    let listed = |of: &str| -> Vec<String> {
        let words = |line: &str| line.split(['\t', '#']).nth(1).unwrap().trim().to_owned();
        ok(&["data-bar", of]).lines().map(words).collect()
    };
    ok(&["data-bar", &file, "B2", "--by-column", "--solid"]);
    assert_eq!(listed(&file), ["B2:B3"]);
    ok(&["data-bar", &file, "Sheet1", "--remove", "1"]);
    ok(&["data-bar", &file, "B:C", "--by-column"]);
    assert_eq!(listed(&file), ["B2:B3", "C2:C3"]);
    ok(&["data-bar", &file, "B2:C3", "--edit", "1"]);
    ok(&["data-bar", &file, "--edit", "1", "--by-column"]);
    assert_eq!(listed(&file), ["B2:B3", "C2:C3", "C2:C3"]);
    assert!(!sheet(&["data-bar", &file, "--by-column"]).status.success());
}

#[test]
fn data_bars_are_added_edited_listed_and_removed() {
    let dir = Sandbox::new("bars");
    let file = s(&dir.path("book.fods"));
    ok(&["new", &file]);
    ok(&["add", &file, "My data"]);
    for (cell, value) in [("A1", "-2"), ("A2", "4"), ("'My data'.C1", "1")] {
        ok(&["set", &file, cell, "--", value]);
    }
    ok(&["data-bar", &file, "A1:A9"]);
    ok(&[
        "data-bar",
        &file,
        "'My data'.C1:C9",
        "E1:E9",
        "--color",
        "green",
        "--negative",
        "#aa5500",
        "--from",
        "10%",
        "--to",
        "=[.G1]*2",
        "--axis",
        "none",
        "--axis-color",
        "#777777",
        "--shortest",
        "5",
        "--longest",
        "90",
        "--solid",
        "--no-number",
    ]);
    let listed = ok(&["data-bar", &file]);
    let lines: Vec<&str> = listed.lines().collect();
    assert!(lines[0].starts_with("Sheet1 1\tA1:A9 #"), "{listed}");
    let green = "#2ecc40";
    assert_eq!(
        lines[1],
        format!(
            "My data 1\tC1:C9 E1:E9 {green}, negative #aa5500, from 10%, to =[.G1]*2, axis none, \
             axis colour #777777, 5 to 90% long, solid, no number"
        )
    );
    // An edit changes what it names and nothing else; a range moves the bar.
    ok(&[
        "data-bar",
        &file,
        "My data",
        "--edit",
        "1",
        "--to",
        "largest",
        "--gradient",
        "--number",
    ]);
    ok(&[
        "data-bar",
        &file,
        "'My data'.D1:D9",
        "--edit",
        "1",
        "--negative",
        "same",
        "--axis",
        "automatic",
    ]);
    let listed = ok(&["data-bar", &file]);
    assert_eq!(
        listed.lines().nth(1).unwrap(),
        format!(
            "My data 1\tD1:D9 {green}, from 10%, to largest, axis automatic, axis colour #777777, \
             5 to 90% long"
        )
    );
    ok(&["data-bar", &file, "My data", "--remove", "1"]);
    assert_eq!(ok(&["data-bar", &file]).lines().count(), 1);
    for wrong in [
        &["data-bar", &file, "A1:A9", "--from", "wide"][..],
        &[
            "data-bar",
            &file,
            "A1:A9",
            "--shortest",
            "95",
            "--longest",
            "5",
        ],
        &["data-bar", &file, "--edit", "7", "--solid"],
        &["data-bar", &file, "--remove", "0"],
        &["data-bar", &file, "--color", "red"],
    ] {
        assert!(!sheet(wrong).status.success(), "{wrong:?}");
    }
    assert_eq!(ok(&["data-bar", &file]).lines().count(), 1);
}

#[test]
fn new_refuses_to_overwrite_without_force() {
    let dir = Sandbox::new("force");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "7"]);

    let output = sheet(&["new", &s(&file)]);
    assert!(!output.status.success());
    assert_eq!(ok(&["get", &s(&file), "A1"]).trim(), "7", "left alone");

    ok(&["new", &s(&file), "--force"]);
    assert_eq!(ok(&["get", &s(&file), "A1"]).trim(), "");
}

/// Find and replace over cells: what is searched is the formula bar's text, a replace is
/// read back by the typing rule, and a formula the replace would break is named and left alone.
#[test]
fn find_and_replace_reach_every_cell_through_the_typing_rule() {
    let dir = Sandbox::new("find");
    let file = dir.path("book.fods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "Apples"]);
    ok(&["set", &s(&file), "B1", "3"]);
    ok(&["set", &s(&file), "B2", "4"]);
    ok(&["set", &s(&file), "B3", "=SUM([.B1:.B2])"]);

    assert_eq!(ok(&["find", &s(&file), "sum"]), "Sheet1.B3\t=SUM(B1:B2)\n");
    assert_eq!(ok(&["find", &s(&file), "apples", "--match-case"]), "");

    ok(&["replace", &s(&file), "B2)", "B2)*2", "--recalc"]);
    assert_eq!(ok(&["get", &s(&file), "B3"]).trim(), "14");

    let output = sheet(&["replace", &s(&file), "SUM(", "SUM"]);
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Sheet1.B3 left as it was"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        ok(&["get", &s(&file), "B3", "--formula"]).trim(),
        "=SUM([.B1:.B2])*2"
    );
}

#[test]
fn values_and_a_formula_survive_being_written_and_read_back() {
    let dir = Sandbox::new("roundtrip");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "1"]);
    ok(&["set", &s(&file), "A2", "2"]);
    ok(&["set", &s(&file), "A3", "=SUM([.A1:.A2])"]);

    assert_eq!(ok(&["get", &s(&file), "A3"]).trim(), "3");
    assert_eq!(
        ok(&["get", &s(&file), "A3", "--formula"]).trim(),
        "=SUM([.A1:.A2])",
        "formula text is stored verbatim, not rewritten"
    );
}

/// `eval` reads the document — same sheet, another sheet, a range — and a formula `set` would
/// refuse is the same error from every form of `eval`, never a `#NAME?` that hides why.
#[test]
fn eval_reads_the_document_and_refuses_what_set_refuses() {
    let dir = Sandbox::new("eval");
    let file = dir.path("book.fods");
    ok(&["new", &s(&file)]);
    ok(&["rename", &s(&file), "Sheet1", "Raw"]);
    ok(&["add", &s(&file), "Report"]);
    ok(&["set", &s(&file), "Raw.S2", "5"]);
    ok(&["set", &s(&file), "Raw.S3", "7"]);
    for (at, formula, value) in [
        ("Raw.A1", "=[.S2]", "5"),
        ("Report.A1", "=[Raw.S2]", "5"),
        ("Report.A1", "=SUM([Raw.S2:Raw.S3])", "12"),
        ("Report.A1", "=SUM([Raw.S2:.S3])", "12"),
    ] {
        assert_eq!(
            ok(&["eval", &s(&file), at, formula]).trim(),
            value,
            "{formula}"
        );
    }

    let path = s(&file);
    let before = std::fs::read(&file).unwrap();
    for (formula, says) in [
        ("=SUM(1,2)", "unexpected character ','"),
        (
            "=SUM([Raw.S2:S3])",
            "the second end of a range needs its own `.`",
        ),
        ("=SUM(S2:S3)", "write [.S2:.S3]"),
        ("=Raw.S2", "write [Raw.S2]"),
    ] {
        for flags in [&[][..], &["--trace"], &["--with", "Raw.S2=1"]] {
            let mut args = vec!["eval", &path, "Raw.A1", formula];
            args.extend_from_slice(flags);
            let failed = sheet(&args);
            let stderr = String::from_utf8_lossy(&failed.stderr);
            assert!(
                !failed.status.success() && stderr.contains(says),
                "{args:?}: {stderr}"
            );
        }
        let failed = sheet(&["set", &path, "Raw.A1", formula]);
        assert!(
            String::from_utf8_lossy(&failed.stderr).contains(says),
            "set {formula}"
        );
    }
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "nothing refused was stored"
    );
}

/// `--today` and `TODAY()` are the day it is where the computer is: at both ends of the world it is
/// never the same one.
#[test]
fn today_is_the_day_it_is_here() {
    let dir = Sandbox::new("today");
    let path = s(&dir.path("book.fods"));
    ok(&["new", &path]);
    let day = |zone: &str| {
        for args in [
            ["set", &path, "A1", "--today"],
            ["set", &path, "B1", "=TODAY()-[.A1]"],
        ] {
            let set = Command::new(env!("CARGO_BIN_EXE_grind"))
                .arg("sheet")
                .args(args)
                .env("GRIND_LOCALE", "none")
                .env("TZ", zone)
                .output()
                .unwrap();
            assert!(set.status.success(), "{set:?}");
        }
        assert_eq!(ok(&["get", &path, "B1"]).trim(), "0", "{zone}");
        ok(&["get", &path, "A1"]).trim().to_owned()
    };
    let (east, west) = (day("<+14>-14"), day("<-12>12"));
    assert!(east > west, "{east} {west}");
}

/// `--display` takes the spelling a formula bar shows and stores OpenFormula, in each command
/// that takes a formula; Excel's `Sheet!A1`, which it cannot mean, is refused with the fix.
#[test]
fn display_syntax_is_read_when_asked_for() {
    let dir = Sandbox::new("display");
    let file = dir.path("book.fods");
    let path = s(&file);
    ok(&["new", &path]);
    ok(&["add", &path, "Data"]);
    ok(&["set", &path, "Data.B2", "4"]);
    ok(&["set", &path, "Data.B3", "6"]);
    ok(&["set", &path, "C1", "=SUM(Data.B2:B3)*2", "--display"]);
    assert_eq!(
        ok(&["get", &path, "C1", "--formula"]).trim(),
        "=SUM([Data.B2:.B3])*2"
    );
    assert_eq!(ok(&["get", &path, "C1"]).trim(), "20");
    assert_eq!(
        ok(&["eval", &path, "A1", "=AVERAGE(Data.B2:B3)", "--display"]).trim(),
        "5"
    );
    let pasted = Command::new(env!("CARGO_BIN_EXE_grind"))
        .args(["sheet", "paste", &path, "D1", "-", "--display"])
        .env("GRIND_LOCALE", "none")
        .env("GRIND_LANGUAGE", "en")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(b"=C1/2\t=D1+1\n")?;
            child.wait()
        })
        .unwrap();
    assert!(pasted.success());
    assert_eq!(ok(&["get", &path, "E1", "--formula"]).trim(), "=[.D1]+1");

    // Without the flag the same text is refused, and so is Excel's sheet syntax either way.
    for (formula, says) in [
        ("=SUM(Data.B2:B3)", "write [Data.B2:.B3]"),
        ("=Data!B2*2", "writes [Data.B2]"),
    ] {
        let refused = sheet(&["set", &path, "F1", formula]);
        assert_eq!(refused.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&refused.stderr).contains(says),
            "{formula}"
        );
    }
    let refused = sheet(&["set", &path, "F1", "=Data!B2", "--display"]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("writes [Data.B2]"));
}

/// Each status `grind --help` documents, and the JSON a failure is under `--format json`: what a
/// script branches on instead of reading the sentence.
#[test]
fn a_failure_has_a_documented_status_and_a_json_form() {
    let dir = Sandbox::new("exit");
    let book = s(&dir.path("book.fods"));
    ok(&["new", &book]);
    let script = dir.path("typo.rhai");
    std::fs::write(&script, "let s = sheet(\"S\");\ns.pushh([1]);\ns").unwrap();
    let failing = dir.path("failing.rhai");
    std::fs::write(
        &failing,
        "fn test_one(d) { assert_eq(1, 2); }\nlet s = sheet(\"S\");\ns.push([1]);\ns",
    )
    .unwrap();
    let missing = s(&dir.path("missing.ods"));
    let script = s(&script);
    let out = s(&dir.path("out.fods"));
    for (args, status, kind) in [
        (
            vec!["sheet", "eval", &book, "A1", "=SUM(1,2)"],
            1,
            Some("refused"),
        ),
        (vec!["sheet", "get", &missing, "A1"], 3, Some("unreadable")),
        (vec!["sheet", "frobnicate"], 2, Some("usage")),
        (vec!["build", &script, "-o", &out], 1, Some("script")),
        (vec!["test", &s(&failing)], 4, None),
    ] {
        let text = grind(&args);
        assert_eq!(text.status.code(), Some(status), "{args:?}");
        let mut json_args = vec!["--format", "json"];
        json_args.extend(&args);
        let json = grind(&json_args);
        assert_eq!(json.status.code(), Some(status), "{json_args:?}");
        if let Some(kind) = kind {
            let stderr = String::from_utf8_lossy(&json.stderr);
            assert_eq!(field(&stderr, "kind"), kind, "{stderr}");
            assert_eq!(field(&stderr, "exit"), status.to_string(), "{stderr}");
            assert!(json.stdout.is_empty(), "{json_args:?}");
        }
    }
    // A script's failure says where, as fields rather than a prefix to parse.
    let json = grind(&["--format", "json", "build", &script, "-o", &out]);
    let stderr = String::from_utf8_lossy(&json.stderr);
    assert_eq!(field(&stderr, "line"), "2", "{stderr}");
    assert_eq!(field(&stderr, "column"), "3", "{stderr}");
    assert!(stderr.contains("did you mean `push`?"), "{stderr}");
}

/// `grind guide` is the page an agent reads first, so every command in it is run here, in order,
/// against the files the ones before it made: a guide that has drifted from the CLI fails.
#[test]
fn every_command_in_the_guide_runs() {
    let guide = ok_top(&["guide"]);
    let dir = Sandbox::new("guide");
    let bin = Path::new(env!("CARGO_BIN_EXE_grind")).parent().unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut ran = 0;
    for line in guide.lines() {
        let Some(command) = line
            .strip_prefix("  ")
            .filter(|c| c.starts_with("grind ") || c.starts_with("printf "))
        else {
            continue;
        };
        let output = Command::new("sh")
            .args(["-c", command])
            .current_dir(&dir.0)
            .env("PATH", &path)
            .env("GRIND_LOCALE", "none")
            .env("GRIND_LANGUAGE", "en")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("HOME")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{command}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        // The guide's examples are what it says they are: none of them leaves a stale cell.
        assert!(
            !String::from_utf8_lossy(&output.stderr).contains("disagree"),
            "{command}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        ran += 1;
    }
    assert!(ran >= 15, "only {ran} commands found in\n{guide}");
    let book = s(&dir.path("book.ods"));
    assert_eq!(ok(&["get", &book, "B4"]).trim(), "7400");
    assert_eq!(ok(&["get", &book, "C4", "--formula"]).trim(), "=[.B4]*1.19");
}

/// Where a loop of `set` calls is the slow way, the help says what the fast one is.
#[test]
fn the_help_points_bulk_writes_at_paste() {
    for command in [&["sheet", "--help"][..], &["sheet", "set", "--help"]] {
        let help = succeeds(grind(command), command);
        assert!(help.contains("`paste`"), "{command:?}");
    }
}

/// `build --help` teaches by example, so each example in it is a script that builds: the help
/// cannot drift from the language it describes.
#[test]
fn the_scripts_in_build_help_build() {
    let help = succeeds(grind(&["build", "--help"]), &["build", "--help"]);
    let dir = Sandbox::new("build-help");
    let mut scripts = 0;
    let mut lines = help.lines().peekable();
    while let Some(line) = lines.next() {
        if !line.starts_with("    let ") {
            continue;
        }
        // An example runs from its `let` to its bare last expression, indented by four.
        let mut source = vec![line.trim_start()];
        while let Some(next) = lines.next_if(|l| l.starts_with("    ")) {
            source.push(next.trim_start());
        }
        let script = dir.path(&format!("example{scripts}.rhai"));
        std::fs::write(&script, source.join("\n")).unwrap();
        let out = dir.path(&format!("example{scripts}.fods"));
        let built = grind(&["build", &s(&script), "-o", &s(&out)]);
        assert!(
            built.status.success(),
            "{}\n{}",
            source.join("\n"),
            String::from_utf8_lossy(&built.stderr)
        );
        scripts += 1;
    }
    assert_eq!(scripts, 2, "a spreadsheet and a text document\n{help}");
    assert!(help.contains("grind definitions"));
}

/// `eval --trace` (`doc/formula-workbench.md` §3.2): every sub-expression on its own line in
/// display syntax, its answer aligned beside it, a branch not taken never evaluated, text
/// quoted so it cannot pass for a number — and the file untouched.
#[test]
fn eval_trace_takes_a_formula_apart_and_writes_nothing() {
    let dir = Sandbox::new("trace");
    let file = dir.path("book.fods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "4"]);
    ok(&["set", &s(&file), "A2", "0"]);
    ok(&["set", &s(&file), "B1", "3"]);
    let before = std::fs::read(&file).unwrap();

    let out = ok(&[
        "eval",
        &s(&file),
        "D5",
        "=IF([.A2]=0;[.B1]&\"\";[.A1]/[.A2])+0",
        "--trace",
    ]);
    let lines: Vec<&str> = out.lines().collect();
    let row = |text: &str| -> Vec<&str> {
        let line = lines
            .iter()
            .find(|l| l.trim_start().starts_with(text))
            .unwrap_or_else(|| panic!("no row for {text} in\n{out}"));
        line.split("  ")
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect()
    };
    assert_eq!(
        row("IF(A2=0;B1&\"\";A1/A2)+0"),
        ["IF(A2=0;B1&\"\";A1/A2)+0", "3"]
    );
    assert_eq!(row("B1&\"\""), ["B1&\"\"", "\"3\""], "text is quoted");
    assert_eq!(row("A1/A2"), ["A1/A2", "not evaluated"]);
    assert!(lines[1].starts_with("  IF("), "indented by depth:\n{out}");
    assert_eq!(std::fs::read(&file).unwrap(), before, "nothing written");

    // What if: `--with` overrides a cell for this evaluation only, read as typing it would be.
    assert_eq!(
        ok(&["eval", &s(&file), "D5", "=[.A1]/[.A2]", "--with", "A2=8"]).trim(),
        "0.5"
    );
    let what_if = ok(&[
        "eval",
        &s(&file),
        "D5",
        "=[.A1]/[.A2]",
        "--with",
        "A2=-2",
        "--with",
        "A1=",
        "--trace",
    ]);
    assert!(
        what_if
            .lines()
            .any(|l| l.split_whitespace().eq(["A1", "empty"])),
        "{what_if}"
    );
    assert!(
        what_if
            .lines()
            .any(|l| l.split_whitespace().eq(["A2", "-2"])),
        "{what_if}"
    );
    assert_eq!(std::fs::read(&file).unwrap(), before, "nothing written");

    // --pretty lays it out over lines, and with --trace each line has its answer.
    let long = "=IF([.A2]=0;ROUND(([.A1]+[.B1])*1.19;2)&\" total\";[.A1]/[.A2])";
    assert_eq!(
        ok(&["eval", &s(&file), "D5", long, "--pretty", "--width", "28"]),
        "=IF(\n    A2=0;\n    ROUND((A1+B1)*1.19;2)\n    & \" total\";\n    A1/A2\n)\n"
    );
    let laid = ok(&[
        "eval",
        &s(&file),
        "D5",
        long,
        "--pretty",
        "--width",
        "28",
        "--trace",
    ]);
    let answer = |start: &str| {
        let line = laid
            .lines()
            .find(|l| l.trim_start().starts_with(start))
            .unwrap();
        line.rsplit("  ").next().unwrap().trim().to_owned()
    };
    assert_eq!(answer("=IF("), "\"8.33 total\"");
    assert_eq!(
        answer("ROUND("),
        "8.33",
        "the ROUND, not the chain it starts"
    );
    assert_eq!(answer("A1/A2"), "not evaluated");
    assert_eq!(
        laid.lines().last(),
        Some(")"),
        "a closing bracket has no answer"
    );

    let omitted = ok(&["eval", &s(&file), "D5", "=IF(TRUE();;1)", "--trace"]);
    assert!(
        omitted.lines().any(|l| l.trim() == "(omitted)"),
        "{omitted}"
    );
}

#[test]
fn a_value_is_typed_by_what_it_looks_like_unless_text_is_forced() {
    let dir = Sandbox::new("types");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "-1.5"]);
    ok(&["set", &s(&file), "A2", "TRUE"]);
    ok(&["set", &s(&file), "A3", "hello"]);
    ok(&["set", &s(&file), "A4", "123", "--text"]);
    ok(&["set", &s(&file), "A5", "=SUM([.A1:.A1])", "--text"]);

    let json = ok(&["--format", "json", "view", &s(&file), "A1:A5"]);
    let types: Vec<&str> = json
        .split("\"type\":\"")
        .skip(1)
        .map(|t| &t[..t.find('"').unwrap()])
        .collect();
    assert_eq!(
        types,
        vec!["float", "boolean", "string", "string", "string"]
    );
    // --text on something starting with '=' stores the text, never a formula.
    assert_eq!(ok(&["get", &s(&file), "A5", "--formula"]).trim(), "");
}

#[test]
fn view_prints_a_tab_separated_grid() {
    let dir = Sandbox::new("view");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "1"]);
    ok(&["set", &s(&file), "B1", "2"]);
    ok(&["set", &s(&file), "A2", "3"]);

    assert_eq!(ok(&["view", &s(&file), "A1:B2"]), "1\t2\n3\t\n");
    // No range at all means the used extent.
    assert_eq!(ok(&["view", &s(&file)]), "1\t2\n3\t\n");
    assert_eq!(
        ok(&["view", &s(&file), "A1:B2", "--max-rows", "1"]),
        "1\t2\n"
    );
}

/// A number format is display only: the stored value must come back untouched, and a
/// formatted cell must still be the number a later formula reads.
#[test]
fn format_changes_what_a_cell_shows_and_not_what_it_holds() {
    let dir = Sandbox::new("format");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "1234.5"]);
    ok(&["set", &s(&file), "A2", "0.075"]);
    ok(&[
        "format",
        &s(&file),
        "A1",
        "currency",
        "--symbol",
        "$",
        "--grouping",
    ]);
    ok(&["format", &s(&file), "A2", "percent", "--decimals", "1"]);

    assert_eq!(ok(&["view", &s(&file), "A1:A2"]), "$1,234.50\n7.5%\n");
    assert_eq!(
        ok(&["view", &s(&file), "A1:A2", "--raw"]),
        "1234.5\n0.075\n"
    );
    // The value a formula sees is the value, not the display.
    ok(&["set", &s(&file), "B1", "=[.A1]*2"]);
    assert_eq!(ok(&["get", &s(&file), "B1", "--raw"]).trim(), "2469");

    // JSON carries both spellings, always, so a consumer picks without re-running.
    let json = ok(&["--format", "json", "get", &s(&file), "A2"]);
    assert_eq!(field(&json, "value"), "0.075");
    assert_eq!(field(&json, "text"), "7.5%");

    // `general` is the absence of a format, and the whole range is one undo step.
    ok(&["format", &s(&file), "A1:A2", "general"]);
    assert_eq!(ok(&["view", &s(&file), "A1:A2"]), "1234.5\n0.075\n");
}

/// A date is a number, and without a format it shows as one. Formatting it is what makes a
/// spreadsheet a spreadsheet.
#[test]
fn a_date_shows_as_a_date_once_the_cell_says_so() {
    let dir = Sandbox::new("format-date");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "=DATE(2026;8;16)"]);
    assert_eq!(ok(&["get", &s(&file), "A1"]).trim(), "46250");

    ok(&["format", &s(&file), "A1", "date"]);
    assert_eq!(ok(&["get", &s(&file), "A1"]).trim(), "2026-08-16");
    assert_eq!(ok(&["get", &s(&file), "A1", "--raw"]).trim(), "46250");
}

/// `--show` is the read half a toolbar needs: `set_style` replaces, so "bold as well" is a
/// read, a merge and a write — and the CLI can do it because a GUI can.
#[test]
fn show_prints_the_styling_a_toolbar_would_merge_into() {
    let dir = Sandbox::new("show");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "1234.5"]);
    assert_eq!(
        ok(&["style", &s(&file), "A1", "--show"]),
        "",
        "a plain cell says nothing"
    );
    assert_eq!(ok(&["format", &s(&file), "A1", "--show"]), "");

    ok(&[
        "style",
        &s(&file),
        "A1",
        "--bold",
        "--background",
        "#ffff00",
    ]);
    let shown = ok(&["style", &s(&file), "A1", "--show"]);
    assert!(shown.contains("fo:font-weight\tbold"), "{shown}");
    assert!(shown.contains("fo:background-color\t#ffff00"), "{shown}");

    // A palette name is the same attribute a GUI's swatch writes — the table is the core's
    // (`style::PALETTE`), so neither shell has its own idea of navy. Its colour reaches a
    // border too, because a name in the file is an attribute LibreOffice drops silently.
    ok(&[
        "style",
        &s(&file),
        "A1",
        "--color",
        "navy",
        "--background",
        "Silver",
        "--border",
        "0.5pt solid red",
    ]);
    let shown = ok(&["style", &s(&file), "A1", "--show"]);
    assert!(shown.contains("fo:color\t#001f3f"), "{shown}");
    assert!(
        shown.contains("fo:background-color\t#dddddd"),
        "case is irrelevant: {shown}"
    );
    assert!(shown.contains("fo:border\t0.5pt solid #ff4136"), "{shown}");
    // A name that is not one says so, and names the palette rather than only the hex form.
    let refused = sheet(&["style", &s(&file), "A1", "--color", "nvy"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("navy"));

    // Merging is the caller's job, and this is what makes it possible: read, add italic,
    // write, and the bold is still there.
    ok(&[
        "style",
        &s(&file),
        "A1",
        "--bold",
        "--italic",
        "--background",
        "#ffff00",
    ]);
    let shown = ok(&["style", &s(&file), "A1", "--show"]);
    assert!(shown.contains("fo:font-style\titalic") && shown.contains("fo:font-weight\tbold"));

    // A format prints the flags that would recreate it, and says that they would.
    ok(&[
        "format",
        &s(&file),
        "A1",
        "currency",
        "--decimals",
        "2",
        "--grouping",
        "--symbol",
        "€",
        "--locale",
        "de-DE",
    ]);
    let shown = ok(&["format", &s(&file), "A1", "--show"]);
    for line in [
        "kind\tcurrency",
        "decimals\t2",
        "grouping\ttrue",
        "symbol\t€",
        "locale\tde-DE",
        "preset\ttrue",
    ] {
        assert!(shown.contains(line), "{line} missing from {shown}");
    }
    // JSON carries the structure rather than the prose, which is what a picker restores from.
    let json = ok(&["--format", "json", "style", &s(&file), "A1", "--show"]);
    assert_eq!(field(&json, "ref"), "A1");
    assert_eq!(field(&json, "font_weight"), "bold");

    // Showing and setting are different requests, and asking for both at once is a mistake
    // clap catches rather than a silent precedence rule.
    assert!(
        !sheet(&["style", &s(&file), "A1", "--show", "--bold"])
            .status
            .success()
    );
    assert!(
        !sheet(&["format", &s(&file), "A1", "date", "--show"])
            .status
            .success()
    );
    assert!(!sheet(&["format", &s(&file), "A1"]).status.success());
    assert!(
        !sheet(&["style", &s(&file), "A1:B2", "--show"])
            .status
            .success()
    );
}

/// The rectangle is bounded, because a format costs an entry per cell.
#[test]
fn formatting_an_absurd_rectangle_fails_instead_of_trying() {
    let dir = Sandbox::new("format-huge");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    let output = sheet(&["format", &s(&file), "A1:ZZ100000", "date"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("more than"),
        "{output:?}"
    );
}

/// An `examples/` file, from the workspace root.
fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace root")
        .join("examples")
        .join(name)
}

/// `grind sheet name <old> --rename <new>`: the named-expression half of `doc/dsl.md` §6.5's
/// Rename row. Every formula and every other name follows; that it is one undo step is
/// `sheet/tests/app.rs`'s to hold, since the CLI keeps no history between invocations.
#[test]
fn renaming_a_name_rewrites_every_use() {
    let dir = Sandbox::new("rename-name");
    let book = s(&dir.path("book.fods"));
    ok(&["new", &book]);
    ok(&["set", &book, "A1", "0.2"]);
    ok(&["name", &book, "rate", "A1"]);
    ok(&["name", &book, "doubled", "=rate*2"]);
    ok(&["set", &book, "B1", "=rate+1"]);

    ok(&["name", &book, "rate", "--rename", "vat"]);
    assert_eq!(ok(&["get", &book, "B1", "--formula"]).trim(), "=vat+1");
    assert_eq!(ok(&["name", &book, "doubled"]).trim(), "vat*2");
    assert!(
        !grind(&["sheet", "name", &book, "rate"]).status.success(),
        "the old name is gone"
    );
    assert!(
        !grind(&["sheet", "name", &book, "vat", "--rename", "doubled"])
            .status
            .success(),
        "a clash is refused rather than merged"
    );
}

/// `grind sheet name <name> --inline`: `doc/dsl.md` §6.5's Inline row. The definition goes into
/// every formula and every other name that used it, bracketed where precedence needs it, and the
/// name is gone.
#[test]
fn inlining_a_name_writes_it_into_every_use() {
    let dir = Sandbox::new("inline-name");
    let book = s(&dir.path("book.fods"));
    ok(&["new", &book]);
    ok(&["set", &book, "A1", "0.2"]);
    ok(&["name", &book, "rate", "=[.$A$1]+0.05"]);
    ok(&["name", &book, "doubled", "=rate*2"]);
    ok(&["set", &book, "B1", "=rate+1"]);

    ok(&["name", &book, "rate", "--inline"]);
    assert_eq!(
        ok(&["get", &book, "B1", "--formula"]).trim(),
        "=[.$A$1]+0.05+1"
    );
    assert_eq!(ok(&["name", &book, "doubled"]).trim(), "([.$A$1]+0.05)*2");
    assert!(
        !grind(&["sheet", "name", &book, "rate"]).status.success(),
        "the name is gone"
    );
}

/// A generated document's totals asserted by the script that generated it, through `grind test`,
/// which fails the command when an assertion does and points at its line.
#[test]
fn a_script_tests_its_own_totals() {
    let json = succeeds(
        grind(&["--format", "json", "test", &s(&example("budget.rhai"))]),
        &[],
    );
    assert_eq!(field(&json, "passed"), "4");
    assert_eq!(field(&json, "failed"), "0");

    // The same model with one number wrong: the command fails, and says where and what.
    let dir = Sandbox::new("test-fails");
    let wrong = dir.path("budget.rhai");
    let source = std::fs::read_to_string(example("budget.rhai"))
        .unwrap()
        .replace(
            "assert_eq(d.cell(\"B8\").value, 3260);",
            "assert_eq(d.cell(\"B8\").value, 3261);",
        );
    std::fs::write(&wrong, &source).unwrap();
    let output = grind(&["test", &s(&wrong)]);
    assert!(!output.status.success(), "a failed test fails the command");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let line = 1 + source.lines().position(|l| l.contains("3261")).unwrap();
    assert!(
        stdout.contains("FAILED\ttest_the_totals_add_up"),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!("budget.rhai:{line}:5: expected 3261, got 3260")),
        "{stdout}"
    );
    assert!(stdout.contains("3 passed, 1 failed"), "{stdout}");

    // A script with no tests is an error rather than a pass.
    let output = grind(&["test", &s(&example("prices/prices.rhai"))]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("defines no tests"));
}

/// `examples/sample-sheet.sh`'s budget, generated: the categories are data, a loop writes the
/// rows, and what comes out is an ordinary document with the same totals.
#[test]
fn a_script_builds_the_budget() {
    let dir = Sandbox::new("build");
    let out = dir.path("budget.fods");
    ok_top(&["build", &s(&example("budget.rhai")), "-o", &s(&out)]);

    // The totals `sum_above()` wrote, and the answer it came to: six categories summed, with
    // no line in the script saying six.
    assert_eq!(
        ok(&["get", &s(&out), "B8", "--formula"]).trim(),
        "=SUM([.B2:.B7])"
    );
    assert_eq!(ok(&["get", &s(&out), "B8", "--raw"]).trim(), "3260");
    assert_eq!(ok(&["get", &s(&out), "C8", "--raw"]).trim(), "3243.29");
    // A formula written for the row it landed on, so nothing is anchored with a `$`.
    assert_eq!(
        ok(&["get", &s(&out), "D5", "--formula"]).trim(),
        "=[.B5]-[.C5]"
    );
    // The styling layered: the header row is bold *and* silver, from two separate lines.
    let shown = ok(&["style", &s(&out), "A1", "--show"]);
    assert!(shown.contains("fo:font-weight\tbold"), "{shown}");
    assert!(shown.contains("fo:background-color\t#dddddd"), "{shown}");
    // A second sheet, reaching back across to the first.
    assert_eq!(ok(&["get", &s(&out), "Journal.B4", "--raw"]).trim(), "6");
    // And it is a document like any other: nothing in it contradicts itself.
    ok_top(&["lint", &s(&out)]);
}

/// A script that sets no widths still gets columns that hold what is in them: the one with a
/// long number is widened, the one whose text runs on over empty cells is not, and a width the
/// script set is kept.
#[test]
fn a_built_sheet_widens_the_columns_its_script_left_alone() {
    let dir = Sandbox::new("build-widths");
    let script = dir.path("wide.rhai");
    std::fs::write(
        &script,
        r#"let s = sheet("Wide");
s.push(["A title that runs on across the empty cells beside it"]);
s.push(["x", 1234567890123.25, 1234567890123.25]);
s.width("C:C", "1cm");
s
"#,
    )
    .unwrap();
    let out = dir.path("wide.fods");
    ok_top(&["build", &s(&script), "-o", &s(&out)]);
    let widths = ok(&["width", &s(&out), "A:C"]);
    assert!(!widths.contains("A\t"), "the title spills: {widths}");
    assert!(widths.contains("B\t"), "the number is held: {widths}");
    assert!(widths.contains("C\t1cm"), "the script's own: {widths}");
}

/// **Data and code, separated** (`doc/generator-spec.md` §3.5): the numbers live in
/// `examples/prices/prices.json` and the script says only what the document is. The walls around that
/// are `grind-build`'s and tested there; this is the end-to-end half — the default data
/// directory is the script's own, so `json("prices.json")` finds the file beside it.
#[test]
fn a_script_reads_its_data_from_beside_itself() {
    let dir = Sandbox::new("build-data");
    let out = dir.path("prices.fods");
    ok_top(&["build", &s(&example("prices/prices.rhai")), "-o", &s(&out)]);

    // A row per item in the JSON, its value computed, and the total over all five.
    assert_eq!(ok(&["get", &s(&out), "B2"]).trim(), "Oak board, 2m");
    assert_eq!(ok(&["get", &s(&out), "F2", "--raw"]).trim(), "414");
    assert_eq!(ok(&["get", &s(&out), "F7", "--raw"]).trim(), "1550.45");
    // The currency symbol and the VAT rate came out of the same file.
    assert!(ok(&["get", &s(&out), "F7"]).contains('\u{20ac}'));
    assert_eq!(
        ok(&["get", &s(&out), "F8", "--formula"]).trim(),
        "=[.F7]*0.19"
    );
}

/// **The worked example of `doc/generator-guide.md`**: four sheets that have to agree with each
/// other, built out of an export nobody edits by hand.
///
/// `budget.rhai` is one table from a list, which is the smallest thing a generator is for. This
/// is the shape that pays for one — nothing in the script is told how many jobs, entries or
/// deliveries there are, so the assertions below are about ranges the script *measured*: a
/// SUMIF whose two ranges cover exactly the rows another loop wrote.
#[test]
fn a_script_builds_a_month_out_of_four_sheets_that_agree() {
    let dir = Sandbox::new("build-timesheet");
    let out = dir.path("month.fods");
    ok_top(&[
        "build",
        &s(&example("timesheet/timesheet.rhai")),
        "-o",
        &s(&out),
    ]);

    // Summary is first because it is the sheet anybody opens, and it was built last because it
    // needed the other three to exist.
    let info = ok_top(&["info", &s(&out)]);
    let sheets: Vec<&str> = info
        .lines()
        .skip(1)
        .filter_map(|line| line.split('\t').next())
        .take(4)
        .collect();
    assert_eq!(sheets, ["Summary", "Time", "Materials", "Rates"], "{info}");

    // The three ranges the summary reads end at the last row of a table the script counted:
    // twenty-two timesheet lines and nine delivery notes, neither of them a number in the
    // script.
    assert_eq!(
        ok(&["get", &s(&out), "D2", "--formula"]).trim(),
        "=SUMIF([Time.$B$2:.$B$23];[.A2];[Time.$E$2:.$E$23])"
    );
    assert_eq!(
        ok(&["get", &s(&out), "F5", "--formula"]).trim(),
        "=SUMIF([Materials.$A$2:.$A$10];[.A5];[Materials.$D$2:.$D$10])"
    );
    // A rate is looked up *in the document* rather than substituted by the script, so the
    // Rates sheet is still the thing that decides one.
    assert_eq!(
        ok(&["get", &s(&out), "Time.F2", "--formula"]).trim(),
        "=VLOOKUP([.D2];[Rates.$A$2:.$B$5];2;FALSE())"
    );
    // The overhead is a name, so the cell says what it means rather than 1.18.
    assert_eq!(
        ok(&["get", &s(&out), "G2", "--formula"]).trim(),
        "=([.E2]+[.F2])*overhead"
    );
    // `sum_above()` summed the four jobs without being told there were four.
    assert_eq!(
        ok(&["get", &s(&out), "E6", "--formula"]).trim(),
        "=SUM([.E2:.E5])"
    );
    assert_eq!(ok(&["get", &s(&out), "D6", "--raw"]).trim(), "149");
    assert_eq!(ok(&["get", &s(&out), "E6", "--raw"]).trim(), "8211.5");
    // One job came in under the target margin, and the document says so about itself.
    assert_eq!(ok(&["get", &s(&out), "B9", "--raw"]).trim(), "1");
    // And it is a document like any other: nothing in it contradicts itself.
    ok_top(&["lint", &s(&out)]);
}

/// **A `.grind` written by hand is a document** — `doc/projection-guide.md`'s subject.
///
/// `examples/quote.grind` was typed in a text editor, and none of its formulas carries an
/// answer: a cached value is optional, which is what lets somebody write a model without doing
/// its arithmetic. Everything below is a fact about that file rather than about the format in
/// general — the format's own guarantee is loop F's.
#[test]
fn a_hand_written_projection_is_a_document() {
    let dir = Sandbox::new("projection-quote");
    let file = dir.path("quote.grind");
    std::fs::copy(example("quote.grind"), &file).expect("copy the example");
    let before = std::fs::read(&file).expect("read it back");

    // It opens, and what it says it holds is what the file says.
    let info = ok_top(&["info", &s(&file)]);
    assert!(info.starts_with("spreadsheet"), "{info}");
    assert!(info.contains("Quote\t23 rows"), "{info}");
    // Nothing in it contradicts itself, before anybody has opened a spreadsheet application.
    ok_top(&["lint", &s(&file)]);

    // The arithmetic was never done by hand, so it is `recalc` that does it.
    ok(&["recalc", &s(&file)]);
    assert_eq!(ok(&["get", &s(&file), "G13", "--raw"]).trim(), "142");
    assert_eq!(ok(&["get", &s(&file), "G17", "--raw"]).trim(), "9625.3214");
    assert_eq!(
        ok(&["get", &s(&file), "G19", "--raw"]).trim(),
        "11550.38568"
    );
    // Labor reads the rate card on the other sheet through a name, so re-pricing the shop is
    // one edit in one place.
    // `of:` is ODF's namespace prefix on a formula, and `recalc` wrote the canonical spelling
    // back over the bare `=…` the file was typed with — tolerance on the way in, strictness on
    // the way out, applied to the project's own format.
    assert_eq!(
        ok(&["get", &s(&file), "F5", "--formula"]).trim(),
        "of:=benchRate"
    );
    assert_eq!(ok(&["get", &s(&file), "G21"]).trim(), "88.0 h");

    // **R6, from the outside**: one cell edited is one line changed, and the comments and the
    // hand alignment either side of it are untouched.
    let calculated = std::fs::read_to_string(&file).expect("read the calculated file");
    ok(&["set", &s(&file), "Assumptions.B2", "65"]);
    let after = std::fs::read_to_string(&file).expect("read the edited file");
    let differing = calculated
        .lines()
        .zip(after.lines())
        .filter(|(one, two)| one != two)
        .count();
    assert_eq!(differing, 1, "one edit, one line of diff");
    assert_eq!(calculated.lines().count(), after.lines().count());
    assert!(
        after.contains("// Larkspur Joinery"),
        "the comments survive"
    );

    // And an untouched save returns the bytes that were read — the strongest form of "the
    // writer never regenerates what nobody touched".
    let copy = dir.path("copy.grind");
    std::fs::copy(example("quote.grind"), &copy).expect("a second copy");
    let round = dir.path("round.grind");
    ok_top(&["convert", &s(&copy), &s(&round)]);
    assert_eq!(before, std::fs::read(&round).expect("the converted copy"));
}

/// The wall, from the outside: a script may not read its way out of the data directory. The
/// message says which wall it hit, because "no such file" would send somebody looking for the
/// file rather than reading the rule.
#[test]
fn a_script_cannot_read_outside_its_data_directory() {
    let dir = Sandbox::new("build-escape");
    let script = dir.path("escape.rhai");
    std::fs::write(&script, "json(\"../../etc/hosts\"); sheet(\"S\")\n").expect("write");

    let output = grind(&["build", &s(&script), "-o", &s(&dir.path("out.fods"))]);
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("`..` leaves it"), "{message}");
    assert!(!dir.path("out.fods").exists(), "nothing was written");
}

/// §2's promise that a generator is testable before it is safe: **the same source produces the
/// same bytes**. No clock, no randomness, and a hasher whose seed is fixed at build time —
/// which is why `Cargo.toml` turns Rhai's default features off.
#[test]
fn building_the_same_script_twice_produces_the_same_bytes() {
    let dir = Sandbox::new("build-twice");
    let (one, two) = (dir.path("one.fods"), dir.path("two.fods"));
    let script = s(&example("budget.rhai"));
    ok_top(&["build", &script, "-o", &s(&one)]);
    ok_top(&["build", &script, "-o", &s(&two)]);
    assert_eq!(
        std::fs::read(&one).expect("the first"),
        std::fs::read(&two).expect("the second"),
        "the same script built the same document twice"
    );
}

/// `examples/loc/` is the generator's showcase: a spreadsheet kept in git as a **build
/// product**, rebuilt from `history.json` at every release by `update.sh`. Two promises, both
/// checked here: the script's own tests pass, and the committed `loc.fods` is exactly what the
/// script builds today — so a change to the writer, or to the script, cannot leave the demo
/// showing something the code no longer produces.
#[test]
fn the_lines_of_code_spreadsheet_is_current() {
    let script = s(&example("loc/loc.rhai"));
    let json = succeeds(grind(&["--format", "json", "test", &script]), &[]);
    assert_eq!(field(&json, "failed"), "0");

    let dir = Sandbox::new("loc");
    let out = dir.path("loc.fods");
    ok_top(&["build", &script, "-o", &s(&out)]);
    // Three charts, each on the sheet it reads: LibreOffice draws one reading a *later* sheet
    // as empty (`examples/loc/loc.rhai`'s header says why).
    assert_eq!(ok(&["chart-list", &s(&out), "Growth"]).lines().count(), 2);
    assert_eq!(ok(&["chart-list", &s(&out), "Crates"]).lines().count(), 1);
    // The committed file is a default build's: without `pdf` the columns' widths are an
    // estimate rather than measured in a font, and so other numbers.
    assert!(
        std::fs::read(&out).unwrap() == std::fs::read(example("loc/loc.fods")).unwrap(),
        "examples/loc/loc.fods is not what examples/loc/loc.rhai builds — run \
         `examples/loc/update.sh --rebuild` and commit the result"
    );
}

/// The kind comes from what the script *returned*, never from the output's name — the same
/// rule `grind_core::kind` follows on the way in.
#[test]
fn a_script_can_build_a_text_document() {
    let dir = Sandbox::new("build-text");
    let out = dir.path("report.fodt");
    ok_top(&["build", &s(&example("report.rhai")), "-o", &s(&out)]);
    let info = ok_top(&["info", &s(&out)]);
    assert!(info.contains("headings"), "{info}");
    assert!(
        ok_top(&["text", "view", &s(&out)]).contains("North led on volume"),
        "the loop wrote a section per region"
    );
}

/// **A series of letters** (`doc/generator-guide.md` §12): one letter per tenancy, worked out
/// from data rather than filled in, and the same bytes for the same data.
#[test]
fn a_script_writes_a_letter_per_tenancy_and_they_add_up() {
    let dir = Sandbox::new("build-nebenkosten");
    let script = s(&example("letters/nebenkosten.rhai"));
    ok_top(&["build", &script, "-o", &s(&dir.path("letters"))]);
    ok_top(&["build", &script, "-o", &s(&dir.path("again"))]);
    for id in ["w1", "w2", "w3a", "w3b", "w4", "w5", "uebersicht"] {
        let name = format!("{id}.fodt");
        assert_eq!(
            std::fs::read(dir.path(&format!("letters/{name}"))).unwrap(),
            std::fs::read(dir.path(&format!("again/{name}"))).unwrap(),
            "{id}: the same data writes the same bytes"
        );
    }

    // Each recipient's letter is a document of its own: one sign-off, and the figures of
    // that tenancy — Frau Musterfrau owes 73,77 € and nobody else's balance is in her letter.
    let w1 = s(&dir.path("letters/w1.fodt"));
    let view = ok_top(&["text", "view", &w1]);
    assert_eq!(view.matches("Mit freundlichen Grüßen").count(), 1);
    assert!(view.contains("Nachzahlung: 73,77 €"), "{view}");
    assert!(!view.contains("145,16"), "another tenant's balance");
    let overview = ok_top(&["text", "view", &s(&dir.path("letters/uebersicht.fodt"))]);
    assert!(overview.contains("Rundungsdifferenz 0,02 €"), "{overview}");
    let out = dir.path("letters/w1.fodt");
    // An error would exit non-zero, which `ok_top` refuses.
    ok_top(&["lint", &s(&out)]);
    let tests = ok_top(&["test", &s(&example("letters/nebenkosten.rhai"))]);
    assert!(tests.contains("3 passed, 0 failed"), "{tests}");
}

/// **A series**: a script that ends with a map of names to documents is built into a directory,
/// one file each — here one DIN 5008 letter per recipient, as PDFs. The same data writes the same
/// bytes, which is what writing a letter series down for an audit asks.
#[test]
fn a_script_that_returns_a_map_of_letters_writes_a_pdf_each() {
    let dir = Sandbox::new("nebenkosten-pdf");
    let script = s(&example("letters/nebenkosten.rhai"));
    let run = |out: &str| {
        ok_top(&["build", &script, "-o", &s(&dir.path(out)), "--as", "pdf"]);
    };
    run("out");
    for id in ["w1", "w2", "w3a", "w3b", "w4", "w5", "uebersicht"] {
        let bytes = std::fs::read(dir.path(&format!("out/{id}.pdf"))).expect(id);
        assert!(bytes.starts_with(b"%PDF-"), "{id}");
    }
    run("again");
    assert_eq!(
        std::fs::read(dir.path("out/w3a.pdf")).unwrap(),
        std::fs::read(dir.path("again/w3a.pdf")).unwrap(),
        "the same data writes the same bytes"
    );
    // Flat ODF by default: the form that diffs.
    ok_top(&["build", &script, "-o", &s(&dir.path("flat"))]);
    assert!(dir.path("flat/w1.fodt").exists());
    // And a file name where a directory belongs is refused rather than half-written.
    let refused = grind(&["build", &script, "-o", &s(&dir.path("one.fodt"))]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("directory"));
}

/// The sender is written twice on purpose — the letterhead and footer in the template
/// (`examples/letters/brief-din5008.fodt`), the same details in the data (`examples/letters/nebenkosten.json`) —
/// because a header can only come from a template. So the two are held to each other here: a
/// letter whose body says one phone number and whose footer says another is the failure this
/// catches.
#[test]
fn the_letter_template_and_the_letter_data_name_the_same_sender() {
    let template =
        std::fs::read_to_string(example("letters/brief-din5008.fodt")).expect("the template");
    let data: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(example("letters/nebenkosten.json")).expect("data"),
    )
    .expect("JSON");
    let landlord = &data["landlord"];
    for field in ["name", "street", "city", "phone", "email", "iban"] {
        let value = landlord[field].as_str().expect(field);
        assert!(
            template.contains(value),
            "the template never says the landlord's {field} ({value:?}) that the data does"
        );
    }
    let signed = landlord["signed"].as_str().expect("signed");
    assert!(
        template.contains(signed),
        "the footer names a different signatory than {signed}"
    );
}

/// **Every script under `examples/` builds, and every one that carries tests passes them.**
///
/// Examples live one directory each when they come with more than the script — data, a
/// template, a wrapper script — so the walk is recursive. A new example is covered by being put
/// there, which is the point: the guide names a few, and nobody should have to remember to
/// add the rest to a list.
#[test]
fn every_example_script_builds_and_passes_its_own_tests() {
    fn scripts(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("a directory").flatten() {
            let path = entry.path();
            if path.is_dir() {
                scripts(&path, found);
            } else if path.extension().is_some_and(|e| e == "rhai")
                && !path.to_string_lossy().ends_with(".d.rhai")
            {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    scripts(&example(""), &mut found);
    assert!(found.len() >= 8, "found only {found:?}");

    let dir = Sandbox::new("every-example");
    for script in found {
        let source = std::fs::read_to_string(&script).expect("a script");
        let text = source.contains("text_from(") || source.contains("text()");
        let out = dir.path(if text { "out.fodt" } else { "out.fods" });
        let built = grind(&["build", &s(&script), "-o", &s(&out)]);
        if !built.status.success()
            && String::from_utf8_lossy(&built.stderr).contains("written into a directory")
        {
            // A series: a script that returned a map of documents.
            ok_top(&["build", &s(&script), "-o", &s(&dir.path("series"))]);
        } else {
            assert!(
                built.status.success(),
                "{script:?}: {}",
                String::from_utf8_lossy(&built.stderr)
            );
        }
        if source.contains("fn test_") {
            let report = ok_top(&["test", &s(&script)]);
            assert!(report.contains(" 0 failed"), "{script:?}: {report}");
        }
    }
}

/// `grind text grammar` lists what the built-in checker finds, one finding a line, and a
/// finding's span is corrected by `grind text correct` (`doc/grammar.md`).
#[test]
fn the_built_in_grammar_checker_answers_from_the_command_line() {
    let dir = Sandbox::new("text-grammar");
    let fodt = dir.path("notes.fodt");
    succeeds(grind(&["text", "new", &s(&fodt)]), &["text", "new"]);
    succeeds(
        grind(&["text", "type", &s(&fodt), "p1", "I saw the the cat."]),
        &["text", "type"],
    );
    let lint = succeeds(grind(&["text", "lint", &s(&fodt)]), &["text", "lint"]);
    assert!(lint.contains("grammar"), "lint reports it too: {lint}");
    let found = succeeds(grind(&["text", "grammar", &s(&fodt)]), &["text", "grammar"]);
    let line = found.lines().next().unwrap_or_default();
    let fields: Vec<&str> = line.split('\t').collect();
    assert_eq!(
        fields[..4],
        ["p1+9", "builtin:repeated-word", "grammar", " the"],
        "{found}"
    );
    succeeds(
        grind(&["text", "correct", &s(&fodt), "p1+9", " the", ""]),
        &["text", "correct"],
    );
    let after = succeeds(grind(&["text", "grammar", &s(&fodt)]), &["text", "grammar"]);
    assert!(after.trim().is_empty(), "{after}");
    let view = succeeds(grind(&["text", "view", &s(&fodt)]), &["text", "view"]);
    assert!(view.contains("I saw the cat."), "{view}");
}

/// A script that fails says where, because a generator whose errors have no line number is a
/// generator nobody debugs.
#[test]
fn a_broken_script_is_an_error_with_a_line_number() {
    let dir = Sandbox::new("build-broken");
    let script = dir.path("broken.rhai");
    std::fs::write(&script, "let s = sheet(\"S\");\ns.push([nope()]);\ns\n").expect("write");

    let output = grind(&["build", &s(&script), "-o", &s(&dir.path("out.fods"))]);
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("broken.rhai:2:"), "{message}");
    assert!(!dir.path("out.fods").exists(), "nothing was written");
}

/// R11 from the outside: the verb exists at the *suite* level and nowhere else. There is no
/// `grind sheet build`, because a script says which kind of document it built.
#[test]
fn build_is_a_suite_level_verb() {
    assert!(!sheet(&["build", "x.rhai"]).status.success());
    let help = ok_top(&["--help"]);
    assert!(help.contains("build"), "{help}");
}

/// CSV in and out, through the two commands rather than through the module's own tests.
///
/// What is checked here is what only the CLI can get wrong: the file is read as bytes and
/// decoded, the delimiter is sniffed from the *content*, and what reaches standard output is
/// what `--out` would have written.
#[test]
fn csv_arrives_and_leaves_through_the_command_line() {
    let dir = Sandbox::new("csv");
    let book = s(&dir.path("book.fods"));
    let source = dir.path("supplier.csv");
    // A German export: semicolons, a comma decimal, a quoted field holding a comma, a product
    // code that must not become a number, and CRLF, which is what Windows tools write.
    std::fs::write(
        &source,
        "Artikel;Nr;Menge;Preis\r\nSchraube;007;120;1.234,50\r\n\"Winkel, gross\";B-2;12;19,99\r\n",
    )
    .unwrap();

    ok(&["new", &book]);
    ok(&["import-csv", &book, &s(&source), "--locale", "de-DE"]);
    // The delimiter was never named: it came out of the file.
    assert_eq!(ok(&["get", &book, "D2", "--raw"]).trim(), "1234.5");
    assert_eq!(ok(&["get", &book, "B2"]).trim(), "007");
    assert_eq!(ok(&["get", &book, "A3"]).trim(), "Winkel, gross");

    // Out again, and the quoting is back where it is needed and nowhere else.
    let out = ok(&["export-csv", &book, "A1:D3"]);
    assert_eq!(
        out,
        "Artikel,Nr,Menge,Preis\nSchraube,007,120,1234.5\n\"Winkel, gross\",B-2,12,19.99\n"
    );
    // TSV is the same command with a different separator, and nothing else.
    assert!(ok(&["export-csv", &book, "A1:B1", "--delimiter", "tab"]).starts_with("Artikel\tNr"));

    // `--out` and standard output agree byte for byte, CRLF and byte-order mark included —
    // the report prints lines and a CRLF file has to survive that.
    let written = dir.path("out.csv");
    ok(&[
        "export-csv",
        &book,
        "A1:B1",
        "--crlf",
        "--bom",
        "--out",
        &s(&written),
    ]);
    let piped = ok(&["export-csv", &book, "A1:B1", "--crlf", "--bom"]);
    assert_eq!(std::fs::read(&written).unwrap(), piped.as_bytes());
    assert_eq!(piped, "\u{feff}Artikel,Nr\r\n");

    // A file in a legacy encoding is a sentence naming the fix, not mojibake in a document.
    let latin = dir.path("latin.csv");
    std::fs::write(&latin, b"a,b\n\xe4,2\n").unwrap();
    let output = sheet(&["import-csv", &book, &s(&latin)]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("not UTF-8"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn what_a_cell_accepts_is_set_asked_and_taken_away() {
    let dir = Sandbox::new("validate");
    let book = s(&dir.path("book.fods"));
    ok(&["new", &book]);
    ok(&["set", &book, "A1", "purple"]);
    ok(&["validate", &book, "A1:A9", "--list", "red", "green"]);
    ok(&["validate", &book, "B1:B9", "--from", "A1:A3", "--warn"]);
    ok(&["validate", &book, "C1", "--formula", "=[.A1]<>[.B1]"]);
    let rules = ok(&["validate", &book]);
    assert_eq!(
        rules,
        "Sheet1 1\tA1:A9\tone of red, green\trefused\n\
         Sheet1 2\tB1:B9\tone of the values of A1:A3\twarned about\n\
         Sheet1 3\tC1\tanything for which A1<>B1 is true\trefused\n"
    );
    assert_eq!(
        ok(&["validate", &book, "B4"]),
        rules.lines().nth(1).unwrap().to_owned() + "\n"
    );

    // Refused, and the file as it was; a warning is said and the entry is made.
    let before = std::fs::read(&book).unwrap();
    let output = sheet(&["set", &book, "A2", "blue"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "grind: A2 accepts one of red, green\n"
    );
    assert_eq!(std::fs::read(&book).unwrap(), before);
    let output = sheet(&["set", &book, "B2", "blue"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("one of the values of A1:A3"));
    // What a cell held already stays, and so does what a file brings.
    assert_eq!(ok(&["get", &book, "A1"]).trim(), "purple");

    for wrong in [
        &["validate", &book, "A1", "--whole", "1", "--list", "a"][..],
        &["validate", &book, "--list", "a"],
        &["validate", &book, "A1", "--error", "alone"],
        &["validate", &book, "A1", "--whole", "1.."],
        &["validate", &book, "A1", "--formula", "SUM("],
        &["validate", &book, "A1", "--from", "nothing"],
        &["validate", &book, "A1", "--anything"],
    ] {
        assert!(!sheet(wrong).status.success(), "{wrong:?}");
    }
    ok(&["validate", &book, "A2:B9", "--clear"]);
    assert_eq!(
        ok(&["validate", &book, "A1:B9"]),
        "Sheet1 1\tA1\tone of red, green\trefused\n\
         Sheet1 2\tB1\tone of the values of A1:A3\twarned about\n"
    );
    ok(&["set", &book, "A2", "blue"]);
}

/// `examples/sample-sheet.sh` is the inventory of what grind can do, and an inventory that is not
/// run is a wish list: a feature that stops working, or a command whose flags change, fails the
/// build.
#[test]
fn the_sample_script_still_builds_its_document() {
    let dir = Sandbox::new("sample");
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace root")
        .join("examples/sample-sheet.sh");

    // Twice into the same directory, because that is how `scripts/run.sh` uses it: the demo is
    // rebuilt on every run, and a step that refuses to replace its own last output breaks the
    // second one.
    for run in 1..=2 {
        let output = Command::new("bash")
            .arg(&script)
            .arg(s(&dir.path("out")))
            .env("GRIND", env!("CARGO_BIN_EXE_grind"))
            .output()
            .expect("bash runs");
        assert!(
            output.status.success(),
            "run {run}:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // Both forms exist, and the document reads back as the one the script described.
    assert!(dir.path("out/sample.ods").exists());
    assert!(dir.path("out/sample.fods").exists());
    let book = s(&dir.path("out/sample.ods"));
    assert_eq!(ok(&["get", &book, "B17"]).trim(), "2026-08-16");
    assert_eq!(ok(&["get", &book, "B17", "--raw"]).trim(), "46250");
    assert_eq!(
        ok(&["get", &book, "B8", "--formula"]).trim(),
        "=SUM([.B2:.B7])"
    );
    // The note across the table is one merge, in both forms.
    for form in ["out/sample.ods", "out/sample.fods"] {
        assert_eq!(
            ok(&["merge", &s(&dir.path(form))]).trim(),
            "Budget.A24\tH24",
            "{form}"
        );
    }
    // Two checkboxes, the second ticked through the CLI — which is its linked cell.
    assert_eq!(ok(&["get", &book, "I3"]).trim(), "TRUE");
    assert!(ok(&["checkbox", &book]).contains("Budget.J3\tlinked to I3"));
    assert_eq!(
        ok(&["comment", &book]),
        "Budget.C5\tIs the deposit in this?\\nAsk the landlord.\tby Ana\ton 2026-08-20T09:30:00\tshown\n"
    );
    assert_eq!(
        ok(&["link", &book]),
        "Budget.M28\tTariffs\thttps://example.org/?a=1&b=2\n"
    );
    assert_eq!(
        ok(&["validate", &book]),
        "Budget 1\tN2:N9\tone of Cash, Card, Transfer\trefused\n\
         Budget 2\tO2:O9\ta whole number from 1 to 5\trefused\tRating: One to five\n\
         Budget 3\tP2:P9\ta date no earlier than 2026-01-01\twarned about\n"
    );
    let bars = ok(&["data-bar", &s(&dir.path("out/bars.fods"))]);
    assert_eq!(bars.lines().count(), 2, "{bars}");
    // The functions beyond the Small Group, over the budget's own rows: rent is the one
    // category both over budget and unpaid, and 2026-08-16 is a Sunday.
    assert_eq!(ok(&["get", &book, "M1", "--raw"]).trim(), "1");
    assert_eq!(ok(&["get", &book, "M5", "--raw"]).trim(), "46265");
    assert_eq!(ok(&["get", &book, "M6", "--raw"]).trim(), "11");
    assert_eq!(ok(&["get", &book, "M8"]).trim(), "$B$8");
    assert_eq!(ok(&["get", &book, "M9", "--raw"]).trim(), "0");
    assert_eq!(ok(&["get", &book, "M11", "--raw"]).trim(), "2000");
    // Groceries and Transport, the two rows the filter leaves showing.
    assert_eq!(ok(&["get", &book, "M12", "--raw"]).trim(), "792.19");
    assert_eq!(ok(&["get", &book, "M27", "--raw"]).trim(), "792.19");
    // The same two rows, chosen by a condition rather than by a filter.
    assert_eq!(ok(&["get", &book, "M13", "--raw"]).trim(), "792.19");
    assert_eq!(ok(&["get", &book, "M14", "--raw"]).trim(), "612.34");
    assert_eq!(ok(&["get", &book, "M15", "--raw"]).trim(), "179.85");
    assert_eq!(ok(&["get", &book, "M16"]).trim(), "Rent: 1,825.50");
    // The reference functions read the same cells the plain references do.
    let actual = |cell: &str| ok(&["get", &book, cell, "--raw"]).trim().to_owned();
    assert_eq!(actual("M21"), actual("C3"));
    assert_eq!(
        actual("M22"),
        actual("C4"),
        "Transport is the third category"
    );
    assert!(
        actual("M23").starts_with("Housing, Groceries"),
        "{}",
        actual("M23")
    );
    assert_eq!(actual("M24"), "1", "rent is the largest actual");
    assert_eq!(actual("M25"), "1850", "1825.50 up to a step of 50");
    assert_eq!(actual("M26"), "8", "January to the end of September");
    let charts = ok(&["chart-list", &book]);
    assert!(
        charts.lines().any(|line| line.contains("\tArea\t")),
        "{charts}"
    );
    // LibreOffice's answer to the same call, to the digits it writes.
    assert_eq!(
        ok(&["get", &book, "M19", "--raw"]).trim(),
        "0.848796117223352"
    );
    // Rows and columns in and out: the checkbox went with its cell and its link with it, and the
    // chart's range grew over two rows and lost one.
    let rows = s(&dir.path("out/rows.fods"));
    assert_eq!(ok(&["checkbox", &rows]).trim(), "Sheet1.E5\tlinked to F5");
    assert!(ok(&["chart-list", &rows]).contains("Sheet1.A1:Sheet1.A4"));
    // Sorted by score, largest first, ties by name; each row's formula went with it.
    let sorted = s(&dir.path("out/sorted.fods"));
    assert_eq!(
        ok(&["view", &sorted]),
        "Name\tScore\tDouble\napple\t3\t6\nbanana\t3\t6\nzebra\t2\t4\nÄpfel\t1\t2\n"
    );
    assert_eq!(ok(&["get", &sorted, "C4", "--formula"]).trim(), "=[.B4]*2");
    // Best first by the list named Ratings, and what it does not have last.
    let rated = s(&dir.path("out/rated.fods"));
    assert_eq!(
        ok(&["view", &rated, "A1:B5"]),
        "Tool\tRating\nplane\texcellent\nsaw\tgood\nrasp\tslow\nfile\tnot rated\n"
    );
    for (order, said) in [
        ("A=Ratings", "not one of those sorted by"),
        ("B=Nowhere", "neither a range of cells nor the name of one"),
        ("B", "expected a column and the cells"),
    ] {
        let output = sheet(&["sort", &rated, "A1:B5", "B", "--order", order]);
        assert!(!output.status.success(), "{order}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(said), "{order}: {stderr}");
    }
    // The same cell summed across every sheet from the budget to the archive.
    assert_eq!(ok(&["get", &book, "Archive.B3", "--raw"]).trim(), "2000");
    // COUNTIF once per criterion in the braces: three budgets over 300, one over 1000.
    assert_eq!(ok(&["get", &book, "Archive.B4", "--raw"]).trim(), "4");
    // FREQUENCY's second band: budgets above 250 and up to 1000.
    assert_eq!(ok(&["get", &book, "Archive.B5", "--raw"]).trim(), "3");
    // Two ranges in one list: six budgets and the archive's four figures.
    assert_eq!(ok(&["get", &book, "Archive.B6", "--raw"]).trim(), "10");
    // A styled and formatted header, and a currency cell whose value is untouched.
    assert_eq!(ok(&["get", &book, "B2", "--raw"]).trim(), "1800");
    assert!(ok(&["get", &book, "B2"]).contains('\u{20ac}'));

    // And it is valid ODF. The sample is the one document that uses every feature there
    // is — formats, styles, dates, names — so it is the strongest thing to hold the
    // RELAX NG schema against. `core/tests/kb.rs` explains the `jing -i`.
    let schema = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace root")
        .join("doc/OpenDocument-v1.4-schema.rng");
    match Command::new("jing")
        .arg("-i")
        .arg(&schema)
        .arg(s(&dir.path("out/sample.fods")))
        .output()
    {
        Err(_) => eprintln!("skipping: no `jing` on PATH; schema validity unchecked"),
        Ok(out) => assert!(
            out.status.success(),
            "examples/sample-sheet.sh writes invalid ODF:\n{}",
            String::from_utf8_lossy(&out.stdout)
        ),
    }
}

#[test]
fn recalc_updates_a_stale_value_and_reports_it() {
    let dir = Sandbox::new("recalc");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "1"]);
    ok(&["set", &s(&file), "A2", "=[.A1]*10"]);
    assert_eq!(ok(&["get", &s(&file), "A2"]).trim(), "10");

    ok(&["set", &s(&file), "A1", "5"]);
    assert_eq!(
        ok(&["get", &s(&file), "A2"]).trim(),
        "10",
        "stale until recalc"
    );

    let json = ok(&["--format", "json", "recalc", &s(&file)]);
    assert_eq!(field(&json, "changed"), "true");
    assert_eq!(ok(&["get", &s(&file), "A2"]).trim(), "50");

    // Nothing left to do, and a no-op is a success.
    let json = ok(&["--format", "json", "recalc", &s(&file)]);
    assert_eq!(field(&json, "changed"), "false");
}

/// This build implements part of OpenFormula, so recalculating a document that uses the rest
/// destroys a good cached value. The warning is the difference between that and silent data
/// loss, and it must not reach stdout.
///
/// The fixture is written by hand because nothing here can produce it: a cached value that
/// disagrees with its formula is what a *document from another program* looks like, and
/// `sheet set` cannot make one — `App::enter` replaces a formula rather than leaving a value
/// beside it.
#[test]
fn recalc_warns_on_stderr_when_it_turns_a_value_into_an_error() {
    let dir = Sandbox::new("spoil");
    let file = dir.path("book.fods");
    std::fs::write(
        &file,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:body>
  <office:spreadsheet>
   <table:table table:name="Sheet1">
    <table:table-column/>
    <table:table-row><table:table-cell table:formula="of:=BESSELJ([.B1];1)" office:value-type="float" office:value="169.625"><text:p>169.625</text:p></table:table-cell></table:table-row>
   </table:table>
  </office:spreadsheet>
 </office:body>
</office:document>"#,
    )
    .unwrap();

    let output = sheet(&["recalc", &s(&file)]);
    assert!(
        output.status.success(),
        "a spoiled value is a warning, not a failure"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("became an error"), "got: {stderr}");
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("became an error"),
        "diagnostics belong on stderr"
    );
}

/// Editing a cell a formula reads leaves the document disagreeing with itself, and that is said:
/// ODF has no dirty bit, so the file claims a total that is no longer the sum of its parts, and
/// LibreOffice shows it stale. A warning rather than an automatic recalculation, for `recalc`'s
/// `spoiled` reason: recalculating a document using a function grind lacks turns good cached
/// values into `#NAME?`, and that choice is the user's.
#[test]
fn editing_a_cell_a_formula_reads_warns_that_the_document_is_stale() {
    let dir = Sandbox::new("stale");
    let file = dir.path("book.fods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "1"]);
    ok(&["set", &s(&file), "A2", "=[.A1]*10"]);
    ok(&["recalc", &s(&file)]);
    assert_eq!(ok(&["get", &s(&file), "A2"]).trim(), "10");

    let output = sheet(&["set", &s(&file), "A1", "5"]);
    assert!(
        output.status.success(),
        "staleness is a warning, not an error"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("1 formula cell now"), "got: {stderr}");
    assert!(
        stderr.contains("sheet recalc"),
        "it must say what to do: {stderr}"
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("recalc"),
        "diagnostics belong on stderr"
    );
    // The stale value really is still on disk — that is the thing being warned about.
    assert_eq!(ok(&["get", &s(&file), "A2"]).trim(), "10");

    // Machine-readable too, so a shell or a script does not have to scrape stderr.
    let json = ok(&["--format", "json", "set", &s(&file), "A1", "6"]);
    assert!(json.contains("\"stale\":1"), "got: {json}");

    // And it goes away once the document agrees with itself again. The field is omitted
    // rather than written as zero, so the common case carries no noise.
    ok(&["recalc", &s(&file)]);
    let json = ok(&["--format", "json", "set", &s(&file), "B9", "0"]);
    assert!(!json.contains("\"stale\""), "got: {json}");
}

/// The point of a name is a formula that reads, so the assertions are formulas.
#[test]
fn a_named_range_can_be_defined_and_used_from_a_formula() {
    let dir = Sandbox::new("names");
    let file = dir.path("book.fods");
    ok(&["new", &s(&file)]);
    for (row, value) in [(1, "10"), (2, "20"), (3, "30"), (4, "40")] {
        ok(&["set", &s(&file), &format!("A{row}"), value]);
    }

    // An address becomes a *named range*: sheet-qualified and absolute on every axis, or it
    // would mean a different range read from another sheet or two rows down.
    ok(&["name", &s(&file), "sales", "A1:A4"]);
    assert_eq!(
        ok(&["name", &s(&file), "sales"]).trim(),
        "[$Sheet1.$A$1:.$A$4]"
    );

    ok(&["set", &s(&file), "C1", "=SUM(sales)"]);
    assert_eq!(ok(&["get", &s(&file), "C1"]).trim(), "100");

    // A leading `=` makes it a named *expression* instead, and one name may use another.
    ok(&["name", &s(&file), "average", "=AVERAGE(sales)"]);
    ok(&["set", &s(&file), "C2", "=average"]);
    assert_eq!(ok(&["get", &s(&file), "C2"]).trim(), "25");

    // Both survive the round trip through the file, which is the only thing that makes a
    // name worth having.
    assert!(ok_top(&["info", &s(&file)]).contains("[$Sheet1.$A$1:.$A$4]"));

    // Redefining is not a second name — §5.11 names are case-consistent — and the name is
    // spelled as it was last defined.
    ok(&["name", &s(&file), "SALES", "A1:A2"]);
    ok(&["recalc", &s(&file)]);
    assert_eq!(ok(&["get", &s(&file), "C1"]).trim(), "30");
    assert_eq!(
        // Lines, not occurrences: `average` mentions `sales` in its own expression.
        ok_top(&["info", &s(&file)])
            .lines()
            .filter(|l| l.to_lowercase().starts_with("sales\t"))
            .count(),
        1,
        "redefining made a second name"
    );
    assert!(
        ok_top(&["info", &s(&file)])
            .lines()
            .any(|l| l.starts_with("SALES\t")),
        "the name keeps its latest spelling"
    );

    // Deleting one a formula still mentions is allowed, and says what it cost.
    let output = sheet(&["name", &s(&file), "sales", "--delete"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("no longer defined"));
    ok(&["recalc", &s(&file)]);
    assert_eq!(ok(&["get", &s(&file), "C1"]).trim(), "#NAME?");

    assert!(
        !sheet(&["name", &s(&file), "sales", "--delete"])
            .status
            .success()
    );
}

/// A name that cannot be lexed, or that a reference would win against, is refused where the
/// user is — storing one means every formula mentioning it says `#NAME?` for good.
#[test]
fn a_name_that_no_formula_could_mention_is_refused() {
    let dir = Sandbox::new("badnames");
    let file = dir.path("book.fods");
    ok(&["new", &s(&file)]);

    for bad in ["A1", "$B$7", "my range", "1st", ""] {
        let output = sheet(&["name", &s(&file), bad, "B1:B2"]);
        assert!(!output.status.success(), "{bad:?} should be refused");
    }
    // And the expression is parsed before it is stored, for the same reason.
    assert!(!sheet(&["name", &s(&file), "ok", "=SUM("]).status.success());
    assert!(
        !sheet(&["name", &s(&file), "ok", "not an address"])
            .status
            .success()
    );
    assert!(
        ok_top(&["info", &s(&file)])
            .lines()
            .all(|l| !l.starts_with("ok"))
    );
}

/// A document with no formulas is never stale, and must not pay for the check.
#[test]
fn a_document_without_formulas_is_never_reported_stale() {
    let dir = Sandbox::new("nostale");
    let file = dir.path("book.fods");
    ok(&["new", &s(&file)]);
    let output = sheet(&["set", &s(&file), "A1", "1"]);
    assert!(String::from_utf8_lossy(&output.stderr).is_empty());
}

#[test]
fn a_sheet_qualified_address_reaches_the_right_sheet() {
    let dir = Sandbox::new("sheets");
    let file = dir.path("two.fods");
    // Two sheets, written by hand: nothing in the core can add one yet.
    std::fs::write(
        &file,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
 xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:body><office:spreadsheet>
  <table:table table:name="First"><table:table-column/>
   <table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row>
  </table:table>
  <table:table table:name="Data"><table:table-column/><table:table-column/>
   <table:table-row><table:table-cell/><table:table-cell/></table:table-row>
   <table:table-row><table:table-cell/><table:table-cell office:value-type="float" office:value="42"/></table:table-row>
  </table:table>
 </office:spreadsheet></office:body></office:document>"#,
    )
    .unwrap();

    assert_eq!(ok(&["get", &s(&file), "Data.B2"]).trim(), "42");
    assert_eq!(
        ok(&["get", &s(&file), "data.b2"]).trim(),
        "42",
        "names match case-insensitively"
    );
    assert_eq!(
        ok(&["get", &s(&file), "A1"]).trim(),
        "1",
        "no sheet means the first"
    );

    let output = sheet(&["get", &s(&file), "Nope.A1"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("no such sheet"));
}

#[test]
fn a_session_carries_undo_across_invocations() {
    let dir = Sandbox::new("session");
    let file = dir.path("book.ods");
    let session = s(&dir.path("book.session"));
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "1", "--session", &session]);
    ok(&["set", &s(&file), "A1", "2", "--session", &session]);
    assert_eq!(ok(&["get", &s(&file), "A1"]).trim(), "2");

    ok(&["undo", &s(&file), "--session", &session]);
    assert_eq!(ok(&["get", &s(&file), "A1"]).trim(), "1");
    ok(&["undo", &s(&file), "--session", &session]);
    assert_eq!(ok(&["get", &s(&file), "A1"]).trim(), "");

    ok(&["redo", &s(&file), "--session", &session]);
    assert_eq!(ok(&["get", &s(&file), "A1"]).trim(), "1");
}

#[test]
fn undoing_with_nothing_left_succeeds_and_says_it_changed_nothing() {
    let dir = Sandbox::new("noop");
    let file = dir.path("book.ods");
    let session = s(&dir.path("book.session"));
    ok(&["new", &s(&file)]);

    let json = ok(&["--format", "json", "undo", &s(&file), "--session", &session]);
    assert_eq!(field(&json, "changed"), "false");
    assert_eq!(field(&json, "written"), "false");
}

#[test]
fn undo_without_a_session_is_an_error_that_names_the_flag() {
    let dir = Sandbox::new("nosession");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);

    let output = sheet(&["undo", &s(&file)]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty(), "errors must not reach stdout");
    assert!(String::from_utf8_lossy(&output.stderr).contains("--session"));
}

#[test]
fn a_dry_run_changes_nothing_on_disk() {
    let dir = Sandbox::new("dryrun");
    let file = dir.path("book.ods");
    let session = dir.path("book.session");
    ok(&["new", &s(&file)]);
    let before = std::fs::read(&file).unwrap();

    let json = ok(&[
        "--format",
        "json",
        "--dry-run",
        "set",
        &s(&file),
        "A1",
        "99",
        "--session",
        &s(&session),
    ]);
    assert_eq!(
        field(&json, "changed"),
        "true",
        "the command did do something"
    );
    assert_eq!(field(&json, "written"), "false", "but not to disk");

    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "the document is untouched"
    );
    assert!(!session.exists(), "a dry run writes no session either");
}

#[test]
fn convert_moves_between_the_package_and_flat_forms() {
    let dir = Sandbox::new("convert");
    let ods = dir.path("book.ods");
    let fods = dir.path("book.fods");
    let back = dir.path("back.ods");
    ok(&["new", &s(&ods)]);
    ok(&["set", &s(&ods), "A1", "1.5"]);
    ok(&["set", &s(&ods), "B1", "text"]);

    ok_top(&["convert", &s(&ods), &s(&fods)]);
    assert!(
        std::fs::read(&fods).unwrap().starts_with(b"<?xml"),
        "flat form is XML"
    );
    assert_eq!(ok(&["view", &s(&fods), "A1:B1"]), "1.5\ttext\n");

    ok_top(&["convert", &s(&fods), &s(&back)]);
    assert_eq!(
        std::fs::read(&back).unwrap()[..2],
        *b"PK",
        "package form is a zip"
    );
    assert_eq!(ok(&["view", &s(&back), "A1:B1"]), "1.5\ttext\n");
}

/// No document is converted behind somebody's back: one whose name does not say its form is saved
/// in the form it has.
#[test]
fn an_edit_keeps_the_form_of_a_file_whose_name_does_not_say_it() {
    let dir = Sandbox::new("form-kept");
    for (app, package, flat) in [("sheet", "a.ods", "a.fods"), ("text", "a.odt", "a.fodt")] {
        for (named, magic) in [(package, "PK"), (flat, "<?xml"), ("a.grind", "grind ")] {
            let made = dir.path(named);
            ok_top(&[app, "new", &s(&made)]);
            for bare in ["bare", "bare.backup"] {
                let bare = dir.path(bare);
                std::fs::copy(&made, &bare).unwrap();
                if app == "sheet" {
                    ok_top(&[app, "set", &s(&bare), "A1", "kept"]);
                } else {
                    ok_top(&[app, "type", &s(&bare), "p1", "kept"]);
                }
                let saved = std::fs::read(&bare).unwrap();
                assert!(saved.starts_with(magic.as_bytes()), "{named} as {bare:?}");
                let shown = ok_top(&[app, "view", &s(&bare)]);
                assert!(shown.contains("kept"), "{named} as {bare:?}: {shown}");
            }
            std::fs::remove_file(&made).unwrap();
        }
    }
}

/// The projection is a *form*, so `convert` reaches it rather than an export verb of its own — out
/// and back, since the projection is bijective with the model: a formula comes back a formula, a
/// style a style.
#[test]
fn convert_reaches_the_projection_and_comes_back() {
    let dir = Sandbox::new("convert-projection");
    let fods = dir.path("book.fods");
    let grind_file = dir.path("book.grind");
    let back = dir.path("back.fods");
    ok(&["new", &s(&fods)]);
    ok(&["set", &s(&fods), "A1", "1.5"]);
    ok(&["set", &s(&fods), "A2", "=[.A1]*2"]);
    ok(&["style", &s(&fods), "A1", "--bold"]);

    ok_top(&["convert", &s(&fods), &s(&grind_file)]);
    let text = std::fs::read_to_string(&grind_file).unwrap();
    assert!(
        text.starts_with("grind spreadsheet\n"),
        "the projection names its kind in its first line: {text}"
    );

    // And every command reads one, because `read_bytes` sniffs the form.
    assert_eq!(ok(&["view", &s(&grind_file), "A1:A2"]), "1.5\n3\n");

    ok_top(&["convert", &s(&grind_file), &s(&back)]);
    assert_eq!(
        ok(&["view", &s(&back), "A2", "--formulas"]).trim(),
        "=[.A1]*2",
        "the formula is still a formula, in ODF syntax verbatim"
    );
    assert_eq!(
        ok(&["style", &s(&back), "A1", "--show"]).trim(),
        "fo:font-weight\tbold",
        "and the style is still a style"
    );
}

/// **A new text document can be typed into**, which is not as obvious as it sounds and was
/// broken for as long as `grind text new` existed.
///
/// A caret lives *in* a block (`loc.rs`), so a document with no blocks has nowhere to put one:
/// `grind text new` wrote an empty `office:text`, and the very next `grind text type … p1` failed
/// with *no block p1*. Every client had it — the four shells all ask the core for the same empty
/// document, and the Windows shell's New Text Document was where somebody finally hit it.
///
/// A new document is therefore **one empty paragraph** (`grind_text::Document::default`), which
/// is also what LibreOffice writes for a blank page and what it hands back for a document with no
/// blocks at all (`text/tests/roundtrip.rs`'s `a_document_with_no_blocks_comes_back_holding_one`
/// measures exactly that). This test is the product-level guard: the two commands a person runs
/// first, in order.
#[test]
fn a_new_text_document_has_a_paragraph_to_type_into() {
    let dir = Sandbox::new("text-new-typable");
    let fodt = dir.path("notes.fodt");
    succeeds(grind(&["text", "new", &s(&fodt)]), &["text", "new"]);

    let counts = succeeds(grind(&["text", "words", &s(&fodt)]), &["text", "words"]);
    assert!(
        counts.contains("1 blocks"),
        "one paragraph, not none: {counts}"
    );

    succeeds(
        grind(&["text", "type", &s(&fodt), "p1", "hello"]),
        &["text", "type"],
    );
    let view = succeeds(grind(&["text", "view", &s(&fodt)]), &["text", "view"]);
    assert!(view.contains("hello"), "{view}");

    // And the file it wrote says so in XML: one `text:p`, which is the shape every word
    // processor writes for a blank page.
    let xml = std::fs::read_to_string(&fodt).unwrap();
    assert!(xml.contains("hello"), "{xml}");
}

/// The same verb, the other application. `grind convert` is suite level — it reads the kind out
/// of the file — so a text document reaches the projection through exactly the same command,
/// which is what makes the projection a *form* rather than a spreadsheet feature.
#[test]
fn convert_reaches_the_projection_for_a_text_document_too() {
    let dir = Sandbox::new("text-projection");
    let fodt = dir.path("report.fodt");
    let out = dir.path("report.grind");
    let back = dir.path("back.fodt");
    succeeds(grind(&["text", "new", &s(&fodt)]), &["text", "new"]);
    succeeds(
        grind(&[
            "text",
            "insert",
            &s(&fodt),
            "--heading",
            "1",
            "--text",
            "Field Notes",
        ]),
        &["text", "insert"],
    );

    ok_top(&["convert", &s(&fodt), &s(&out)]);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.starts_with("grind text\n"), "{text}");
    assert!(text.contains("h 1 \"Field Notes\""), "{text}");

    ok_top(&["convert", &s(&out), &s(&back)]);
    let view = succeeds(grind(&["text", "view", &s(&back)]), &["text", "view"]);
    assert!(view.contains("Field Notes"), "{view}");
}

/// Editing a `.grind` in place, both applications, rewrites one line and leaves everything the
/// model has no room for as it was. A CLI test, since the core's tests prove `write_bytes` splices
/// and this proves the product does: `grind sheet set book.grind` picks the projection form from
/// the name, finds the retained text on the document it read, and puts the file back.
#[test]
fn editing_a_projection_in_place_rewrites_one_line() {
    let dir = Sandbox::new("projection-r6");

    let book = dir.path("book.grind");
    std::fs::write(
        &book,
        "grind spreadsheet\n\n// Q3 forecast, by hand.\nsheet Sales {\n    at A1 {\n        \
         row North   4200    4800\n    }\n}\n",
    )
    .unwrap();
    let before = std::fs::read_to_string(&book).unwrap();
    ok(&["set", &s(&book), "B1", "4300"]);
    let after = std::fs::read_to_string(&book).unwrap();
    assert_eq!(
        changed_lines(&before, &after),
        [(
            "        row North   4200    4800",
            "        row North   4300    4800"
        )],
        "one value, and the alignment either side of it is the file's own"
    );
    assert!(after.contains("// Q3 forecast, by hand."), "{after}");

    let report = dir.path("report.grind");
    std::fs::write(
        &report,
        "grind text\n\n// The chapter this file is about.\nh 1 \"Addresses\"\n\np \"A paragraph.\"\n",
    )
    .unwrap();
    let before = std::fs::read_to_string(&report).unwrap();
    succeeds(
        grind(&["text", "type", &s(&report), "p2", "Another "]),
        &["text", "type"],
    );
    let after = std::fs::read_to_string(&report).unwrap();
    assert_eq!(
        changed_lines(&before, &after),
        [("p \"A paragraph.\"", "p \"Another A paragraph.\"")]
    );
    assert!(
        after.contains("// The chapter this file is about."),
        "{after}"
    );
}

/// **A spreadsheet written without doing the arithmetic** (`doc/projection-sheet.md`). The cached
/// value is optional — `cell B5 "=SUM([.B2:.B4])"` is a whole cell — and `recalc` fills the
/// answers in. A CLI test because what matters happens between forms: a formula with no cached
/// value must count in the used extent the ODF writer emits, or converting the model to `.fods`
/// writes no formulas at all.
#[test]
fn a_model_written_without_its_answers_keeps_them_through_every_form() {
    let dir = Sandbox::new("no-math");
    let model = dir.path("model.grind");
    std::fs::write(
        &model,
        "grind spreadsheet

// Written by hand. No arithmetic was done by the author.
         sheet Budget {
    at A1 {
        row Rent      1800
        row Food      520
    }
         
    cell B3 \"=SUM([.B1:.B2])\"
    cell B4 \"=[.B3]*12\"
}
",
    )
    .unwrap();

    // It reads, and the formulas are there with nothing cached for them.
    assert_eq!(
        ok(&["get", &s(&model), "B3", "--formula"]).trim(),
        "of:=SUM([.B1:.B2])"
    );
    assert_eq!(ok(&["get", &s(&model), "B3"]).trim(), "", "no answer yet");

    // Through ODF — both forms, since the package regenerates and the flat one splices.
    for (name, form) in [("model.fods", "flat"), ("model.ods", "package")] {
        let out = dir.path(name);
        ok_top(&["convert", &s(&model), &s(&out)]);
        assert_eq!(
            ok(&["get", &s(&out), "B4", "--formula"]).trim(),
            "of:=[.B3]*12",
            "{form}: the formula did not survive the conversion"
        );
    }

    // `recalc` gives it answers — in the projection itself, a line of diff per cell, with
    // everything the model has no room for still there.
    let before = std::fs::read_to_string(&model).unwrap();
    ok(&["recalc", &s(&model)]);
    let after = std::fs::read_to_string(&model).unwrap();
    assert_eq!(ok(&["get", &s(&model), "B3"]).trim(), "2320");
    assert_eq!(ok(&["get", &s(&model), "B4"]).trim(), "27840");
    assert_eq!(
        changed_lines(&before, &after).len(),
        2,
        "one line per formula"
    );
    assert!(after.contains("// Written by hand."), "{after}");
}

/// Which lines two texts differ on, as `(before, after)`.
fn changed_lines<'a>(before: &'a str, after: &'a str) -> Vec<(&'a str, &'a str)> {
    let (a, b): (Vec<_>, Vec<_>) = (before.lines().collect(), after.lines().collect());
    assert_eq!(a.len(), b.len(), "a splice does not change the line count");
    a.into_iter().zip(b).filter(|(x, y)| x != y).collect()
}

/// `doc/flat-first.md`: naming `.ods` or `.odt` asks for a package and gets one; naming
/// anything else — a bare stem most of all — gets flat XML, because the whole point of R6's
/// diffable writer is lost the moment the file it applies to is a zip.
///
/// Both applications, and the extensionless case in both, because this is a *product* default
/// rather than a spreadsheet one and a suite that applied it to half its document types would
/// be worse than one that did not apply it at all.
#[test]
fn a_name_that_does_not_ask_for_a_package_gets_flat_xml() {
    let dir = Sandbox::new("flat-first");
    let zip = |path: &Path| std::fs::read(path).unwrap()[..2] == *b"PK";

    for (app, stem, package) in [
        ("sheet", "book", "book.ods"),
        ("text", "report", "report.odt"),
    ] {
        let bare = dir.path(stem);
        let named = dir.path(package);
        succeeds(grind(&[app, "new", &s(&bare)]), &["new", stem]);
        succeeds(grind(&[app, "new", &s(&named)]), &["new", package]);

        assert!(!zip(&bare), "{stem}: a name asking for nothing is flat");
        assert!(zip(&named), "{package}: a name asking for a package is one");
        // And both are still documents of the right kind, read back through the sniffer that
        // never looks at the name.
        for path in [&bare, &named] {
            let report = succeeds(grind(&["--format", "json", "info", &s(path)]), &["info"]);
            assert!(
                report.contains(match app {
                    "sheet" => "spreadsheet",
                    _ => "text document",
                }),
                "{}: {report}",
                s(path)
            );
        }
    }
}

#[test]
fn clear_empties_a_cell_and_can_keep_the_computed_value() {
    let dir = Sandbox::new("clear");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["set", &s(&file), "A1", "4"]);
    ok(&["set", &s(&file), "A2", "=[.A1]*2"]);

    ok(&["clear", &s(&file), "A2", "--formula-only"]);
    assert_eq!(ok(&["get", &s(&file), "A2"]).trim(), "8", "the value stays");
    assert_eq!(ok(&["get", &s(&file), "A2", "--formula"]).trim(), "");

    ok(&["clear", &s(&file), "A2"]);
    assert_eq!(ok(&["get", &s(&file), "A2"]).trim(), "");
}

#[test]
fn fmt_normalises_a_formula_without_touching_a_document() {
    // §5.5 Table 1: `^` is left-associative, so `2^3^2` needs no brackets and means 64.
    assert_eq!(ok(&["fmt", "=2^3^2"]).trim(), "=2^3^2");
    assert_eq!(ok(&["fmt", "=SUM([.A1:.A2])"]).trim(), "=SUM([.A1:.A2])");

    let output = sheet(&["fmt", "=SUM("]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty(), "{:?}", output.stdout);
}

#[test]
fn functions_lists_what_this_build_implements() {
    let output = sheet(&["functions"]);
    let out = String::from_utf8_lossy(&output.stdout);
    // Standard output is the list alone, one callable name per line, so a script can loop
    // over it; the claim goes to standard error.
    assert!(out.lines().all(|name| !name.contains(' ')), "{out}");
    assert!(out.lines().any(|name| name == "SUM"));
    assert!(out.lines().any(|name| name == "COM.MICROSOFT.MAXIFS"));
    assert!(out.lines().any(|name| name == "LEGACY.NORMSINV"));
    assert!(!out.contains("BESSELJ"), "not in the Small Group");
    let summary = String::from_utf8_lossy(&output.stderr);
    assert!(summary.contains("of the Small Group's 110"), "{summary}");
    // The functions moved in by explicit decision are counted apart from the claim, so the
    // summary is never the nonsense "146 of 110".
    assert!(summary.contains(" beyond it: "), "{summary}");
    for name in ["COLUMN", "IFERROR", "ROW"] {
        assert!(summary.contains(name), "{name} missing from {summary}");
    }
    let filtered = sheet(&["functions", "--filter", "ifs"]);
    assert!(filtered.stderr.is_empty(), "a filtered list makes no claim");
}

#[test]
fn functions_as_json_are_objects_with_their_syntax() {
    let out = grind(&[
        "--format",
        "json",
        "sheet",
        "functions",
        "--filter",
        "SUMIFS",
    ]);
    let json = String::from_utf8_lossy(&out.stdout);
    assert_eq!(field(&json, "name"), "SUMIFS");
    assert!(
        field(&json, "syntax").starts_with("SUMIFS( Reference R ;"),
        "{json}"
    );
    assert_eq!(field(&json, "section"), "6.16.63");
}

/// `--help` is how a script's author, or an agent, learns the formula language: each command
/// that takes a formula says what it is and how a reference, a range and a separator are written.
#[test]
fn the_help_of_every_command_taking_a_formula_teaches_its_syntax() {
    for command in [
        &["sheet", "--help"][..],
        &["sheet", "set", "--help"],
        &["sheet", "eval", "--help"],
        &["sheet", "paste", "--help"],
        &["sheet", "fmt", "--help"],
        &["sheet", "functions", "--help"],
    ] {
        let help = succeeds(grind(command), command);
        for needle in [
            "OpenFormula",
            "[Data.A1:.B9]",
            "separated by ;",
            "COM.MICROSOFT.",
        ] {
            assert!(help.contains(needle), "{command:?} --help lacks {needle}");
        }
    }
}

#[test]
fn functions_long_adds_the_alias_and_category_beside_the_spec_signature() {
    let out = ok(&["functions", "--long", "--filter", "pv"]);
    assert!(out.contains("Present Value"), "{out}");
    assert!(out.contains("Financial"), "{out}");
    assert!(out.contains("§6.12.41"), "{out}");
}

#[test]
fn fmt_friendly_explains_a_formula_without_touching_a_document() {
    let out = ok(&["fmt", "--friendly", "=ROUND([.A1];2)"]);
    assert_eq!(out.trim(), "Round(Value: A1, Digits: 2)");

    // Read-only: never a fourth spelling of the formula, so it cannot be combined with the
    // two that do round-trip.
    let output = sheet(&["fmt", "--friendly", "--display", "=SUM([.A1])"]);
    assert!(!output.status.success());
}

#[test]
fn a_malformed_address_fails_without_writing_anything() {
    let dir = Sandbox::new("badaddr");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    let before = std::fs::read(&file).unwrap();

    for bad in ["SUM(A1)", "1+1", ""] {
        let output = sheet(&["set", &s(&file), bad, "1"]);
        assert!(!output.status.success(), "{bad} should not be an address");
        assert!(output.stdout.is_empty(), "errors must not reach stdout");
    }
    // `get` takes one cell, not a range.
    assert!(!sheet(&["get", &s(&file), "A1:B2"]).status.success());
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn a_missing_file_reports_the_path() {
    let output = sheet(&["get", "/nonexistent/book.ods", "A1"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("/nonexistent/book.ods"));
}

/// The whole sheet lifecycle through the CLI, on disk: a sheet is only real once it comes
/// back out of the file it was written to.
#[test]
fn a_sheet_can_be_added_renamed_and_deleted_from_the_cli() {
    let dir = Sandbox::new("sheets");
    let file = dir.path("book.ods");
    ok(&["new", &s(&file)]);
    ok(&["add", &s(&file), "Data"]);
    ok(&["set", &s(&file), "Data.A1", "7"]);
    assert_eq!(ok(&["get", &s(&file), "Data.A1"]).trim(), "7");

    // Case-insensitively, the way a reference resolves a sheet name (§5.8).
    ok(&["rename", &s(&file), "data", "Q3 Actuals"]);
    assert_eq!(ok(&["get", &s(&file), "'Q3 Actuals'.A1"]).trim(), "7");

    let output = sheet(&["add", &s(&file), "q3 actuals"]);
    assert!(!output.status.success(), "a duplicate name is refused");

    ok(&["move", &s(&file), "Q3 Actuals", "1"]);
    let json = ok_top(&["--format", "json", "info", &s(&file)]);
    let first = json.find("Q3 Actuals").unwrap();
    assert!(first < json.find("Sheet1").unwrap(), "moved first: {json}");
    let output = sheet(&["move", &s(&file), "Sheet1", "3"]);
    assert!(!output.status.success(), "there is no third place");

    ok(&["remove", &s(&file), "Q3 Actuals"]);
    let json = ok_top(&["--format", "json", "info", &s(&file)]);
    assert!(!json.contains("Q3 Actuals"), "gone from the file: {json}");

    let output = sheet(&["remove", &s(&file), "Sheet1"]);
    assert!(!output.status.success(), "the last sheet stays");

    // With no name, the one every window's Add Sheet offers: the first `SheetN` not taken,
    // compared without regard to case — so a `sheet3` already there is skipped.
    ok(&["rename", &s(&file), "Sheet1", "sheet2"]);
    ok(&["add", &s(&file)]);
    ok(&["add", &s(&file)]);
    let json = ok_top(&["--format", "json", "info", &s(&file)]);
    assert!(
        json.contains("\"Sheet1\"") && json.contains("\"Sheet3\""),
        "{json}"
    );
}

/// Deleting a sheet is undoable across invocations, which is the whole reason the inverse
/// carries the sheet rather than its name.
#[test]
fn undoing_a_deleted_sheet_from_a_session_restores_its_cells() {
    let dir = Sandbox::new("sheet-undo");
    let file = dir.path("book.ods");
    let session = dir.path("session.json");
    ok(&["new", &s(&file)]);
    ok(&["add", &s(&file), "Data"]);
    ok(&["set", &s(&file), "Data.B2", "kept"]);

    ok(&["--session", &s(&session), "remove", &s(&file), "Data"]);
    ok(&["--session", &s(&session), "undo", &s(&file)]);
    assert_eq!(ok(&["get", &s(&file), "Data.B2"]).trim(), "kept");
}

/// The text sample's twin of the test above, and the same rule: a feature without a line in
/// `examples/sample-text.sh` is a feature nobody can see.
#[test]
fn the_text_sample_script_still_builds_its_document() {
    let dir = Sandbox::new("sample-text");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace root");

    // Twice into the same directory, as `scripts/run.sh` does — see the sheet sample's test.
    for run in 1..=2 {
        let output = Command::new("bash")
            .arg(root.join("examples/sample-text.sh"))
            .arg(s(&dir.path("out")))
            .env("GRIND", env!("CARGO_BIN_EXE_grind"))
            .output()
            .expect("bash runs");
        assert!(
            output.status.success(),
            "run {run}:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // Both forms exist, and the document reads back as the one the script described.
    assert!(dir.path("out/sample.fodt").exists());
    assert!(dir.path("out/sample.odt").exists());
    assert!(
        std::fs::read(dir.path("out/sample.pdf"))
            .expect("the PDF was written")
            .starts_with(b"%PDF-")
    );
    let doc = s(&dir.path("out/sample.fodt"));

    // The move happened: the appendix is now the first section.
    let outline = ok_top(&["text", "outline", &doc]);
    let first = outline.lines().next().expect("a heading");
    assert!(first.ends_with("Appendix"), "{outline}");

    // The bookmark still names the block it was put on, after a section moved above it.
    assert_eq!(
        ok_top(&["text", "get", &doc, "#addresses"]).trim(),
        "Addresses"
    );

    // Spaces XML would have collapsed came back.
    assert!(
        ok_top(&["text", "view", &doc]).contains("columns:    one    two    three"),
        "a run of spaces survived the round trip"
    );

    // And it is valid ODF, held against the same schema `sample.fods` is.
    let schema = root.join("doc/OpenDocument-v1.4-schema.rng");
    match Command::new("jing")
        .arg("-i")
        .arg(&schema)
        .arg(&doc)
        .output()
    {
        Ok(out) => assert!(
            out.status.success(),
            "sample.fodt is not valid ODF:\n{}",
            String::from_utf8_lossy(&out.stdout)
        ),
        Err(_) => eprintln!("skipping: no `jing` on PATH; schema validity unchecked"),
    }
}

/// `grind lint` from the outside: the exit status, the two application verbs, the suite-level one,
/// and that nothing is written.
#[test]
fn lint_reports_what_a_document_says_about_itself_and_writes_nothing() {
    let dir = Sandbox::new("lint");
    let file = dir.path("book.fods");
    let f = s(&file);

    ok(&["new", &f]);
    ok(&["set", &f, "A1", "2"]);
    ok(&["set", &f, "A2", "=[.A1]*2"]);
    ok(&["recalc", &f]);
    assert!(
        ok(&["lint", &f]).contains("no problems found"),
        "a document that agrees with itself has nothing to say"
    );

    // Edit a cell the formula reads, without recalculating: the document now says two
    // different things about A2, which is exactly the rule.
    ok(&["set", &f, "A1", "5"]);
    let before = std::fs::read(&file).expect("the document is there");
    let report = ok(&["lint", &f]);
    assert!(report.contains("stale-value"), "{report}");
    assert!(report.contains("Sheet1.A2"), "{report}");
    assert_eq!(
        std::fs::read(&file).expect("still there"),
        before,
        "linting a document must leave its bytes exactly as they were"
    );

    // A warning is not a failure — CI gates on errors only — and `--off` silences a rule.
    assert!(sheet(&["lint", &f]).status.success());
    assert!(!ok(&["lint", &f, "--off", "stale-value"]).contains("stale-value"));

    // `--rules` is the list, from the same array the linter runs.
    let rules = ok(&["lint", &f, "--rules"]);
    for id in [
        "stale-value",
        "missing-sheet",
        "empty-reference",
        "inconsistent-formula",
        "short-range",
        "hard-coded-input",
        "unread-result",
        "unspellable",
    ] {
        assert!(rules.contains(id), "--rules omits {id}:\n{rules}");
    }

    // An error exits non-zero. A formula naming a sheet that is gone is one.
    ok(&["set", &f, "B1", "=[Gone.A1]"]);
    let failed = sheet(&["lint", &f]);
    assert!(!failed.status.success(), "an error fails the command");
    assert!(String::from_utf8_lossy(&failed.stdout).contains("missing-sheet"));

    // The suite-level verb reads the kind out of the file and runs the same rules.
    let top = grind(&["lint", &f]);
    assert!(String::from_utf8_lossy(&top.stdout).contains("missing-sheet"));

    // And the word processor's half, through the same shape of report.
    let doc = dir.path("report.fodt");
    let d = s(&doc);
    succeeds(grind(&["text", "new", &d]), &["text", "new"]);
    succeeds(
        grind(&["text", "insert", &d, "--heading", "1", "--text", "One"]),
        &["text", "insert"],
    );
    succeeds(
        grind(&["text", "insert", &d, "--heading", "3", "--text", "Too deep"]),
        &["text", "insert"],
    );
    let text_report = ok_top(&["text", "lint", &d]);
    assert!(text_report.contains("heading-skip"), "{text_report}");
    assert!(
        ok_top(&["lint", &d]).contains("heading-skip"),
        "so does the suite-level verb"
    );
}

/// A finding in a `.grind` names the line and column it is on — `file:line:col:` in front, a
/// `location` in the JSON — which is what an editor's problem matcher needs (`doc/init.md` §2).
/// The address stays, and a document from any other form reports exactly as it always did.
#[test]
fn lint_puts_a_projection_finding_on_its_line() {
    let dir = Sandbox::new("lint-lines");
    let file = dir.path("book.grind");
    let f = s(&file);
    // Hand-spelled, with a comment and alignment the writer would not produce, so the line
    // numbers can only come from the file as read.
    std::fs::write(
        &file,
        "grind spreadsheet\n\n// two lines above the sheet\nsheet Sheet1 {\n    cell A1   1\n    cell B1   \"=[Gone.A1]\"\n}\n",
    )
    .expect("written");

    let failed = grind(&["lint", &f]);
    let report = String::from_utf8_lossy(&failed.stdout);
    assert!(
        report.contains(&format!("{f}:6:5: Sheet1.B1: error: ")),
        "the cell node is on line 6, after its indentation:\n{report}"
    );

    let json = grind(&["--format", "json", "lint", &f]);
    let json: serde_json::Value = serde_json::from_slice(&json.stdout).expect("json");
    let location = &json["diagnostics"][0]["location"];
    assert_eq!(location["line"], 6, "{json}");
    assert_eq!(location["column"], 5, "{json}");

    // The same document as a flat file has no lines to give, and says only the address.
    let flat = dir.path("book.fods");
    succeeds(grind(&["convert", &f, &s(&flat)]), &["convert"]);
    let json = grind(&["--format", "json", "lint", &s(&flat)]);
    let json: serde_json::Value = serde_json::from_slice(&json.stdout).expect("json");
    assert_eq!(json["diagnostics"][0]["at"], "Sheet1.B1");
    assert!(json["diagnostics"][0].get("location").is_none(), "{json}");

    // And the word processor's: a block is a node, located the same way.
    let text = dir.path("notes.grind");
    std::fs::write(&text, "grind text\n\nh 1 \"One\"\n\nh 3 \"Too deep\"\n").expect("written");
    let report = ok_top(&["lint", &s(&text)]);
    assert!(
        report.contains(&format!("{}:5:1: p2: warning: ", s(&text))),
        "{report}"
    );
}

/// `grind project` reads the kind out of the file and prints exactly what the application's
/// own verb prints — the property git's `textconv` relies on, since it cannot say which kind a
/// file is (`doc/init.md` §3.8).
#[test]
fn project_at_the_suite_level_is_the_application_verb() {
    let dir = Sandbox::new("project-top");
    let book = s(&dir.path("book.ods"));
    ok(&["new", &book]);
    ok(&["set", &book, "A1", "2"]);
    let notes = s(&dir.path("notes.odt"));
    succeeds(grind(&["text", "new", &notes]), &["text", "new"]);

    for (app, file) in [("sheet", &book), ("text", &notes)] {
        for flag in [None, Some("--anchors"), Some("--tokens")] {
            let mut top = vec!["project", file.as_str()];
            let mut own = vec![app, "project", file.as_str()];
            top.extend(flag);
            own.extend(flag);
            assert_eq!(ok_top(&top), ok_top(&own), "{app} {flag:?}");
        }
    }
    assert!(ok_top(&["project", &book]).starts_with("grind spreadsheet\n"));
}

/// Renaming a sheet from the outside carries the formulas that named it, in one undo step, and the
/// document is clean afterwards.
#[test]
fn renaming_a_sheet_rewrites_the_formulas_that_named_it() {
    let dir = Sandbox::new("rename");
    let file = dir.path("book.fods");
    let f = s(&file);

    ok(&["new", &f]);
    ok(&["add", &f, "Data"]);
    ok(&["set", &f, "Data.A1", "10"]);
    ok(&["set", &f, "A1", "=SUM([Data.A1:.A2])"]);
    ok(&["name", &f, "total", "Data.A1:A2"]);

    ok(&["rename", &f, "Data", "Figures"]);
    assert_eq!(
        ok(&["get", &f, "A1", "--formula"]).trim(),
        "=SUM([Figures.A1:.A2])",
        "the formula follows the sheet"
    );
    assert!(
        ok(&["name", &f, "total"]).contains("Figures"),
        "and so does the named expression"
    );
    // Which is the whole point: the document no longer names a sheet that is not there.
    assert!(ok(&["lint", &f]).contains("no problems found"));

    // One undo step, however many references it touched — which needs a session file, since
    // the CLI's history has to outlive the process (`grind sheet undo`).
    let session = s(&dir.path("session.json"));
    ok(&["--session", &session, "rename", &f, "Figures", "Ledger"]);
    ok(&["--session", &session, "undo", &f]);
    assert_eq!(
        ok(&["get", &f, "A1", "--formula"]).trim(),
        "=SUM([Figures.A1:.A2])",
        "one undo took the whole rename back, references and all"
    );
}

/// `grind sheet import` carries values and formulas, and the result is an ODF document every other
/// verb reads — the workbook is never consulted again. The vendored sample is the oracle's own
/// conversion of a small budget, so what it holds is known without opening it.
#[test]
fn an_imported_workbook_arrives_with_its_values() {
    let dir = Sandbox::new("import-xlsx");
    let book = s(&dir.path("imported.fods"));
    let sample = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../xlsx/tests/data/sample.xlsx"
    );

    let json = succeeds(
        grind(&["--format", "json", "sheet", "import", sample, &book]),
        &[],
    );
    assert_eq!(field(&json, "cells"), "6");
    assert_eq!(field(&json, "over_budget"), "0");
    assert_eq!(field(&json, "formulas"), "1");

    assert_eq!(ok(&["get", &book, "A1"]).trim(), "Region");
    assert_eq!(ok(&["get", &book, "B2", "--raw"]).trim(), "120");
    // Excel's `B2*2`, in ODF's own syntax — and Excel's cached answer beside it, because
    // nothing is evaluated on import.
    assert_eq!(ok(&["get", &book, "B3", "--formula"]).trim(), "=[.B2]*2");
    assert_eq!(ok(&["get", &book, "B3", "--raw"]).trim(), "240");
}

/// `--strict` fails a conversion that lost anything, writes nothing, and still says what was lost.
/// The vendored sample loses nothing; a corpus workbook with a pivot table does.
#[test]
fn a_strict_import_refuses_a_lossy_conversion() {
    let dir = Sandbox::new("import-strict");
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../xlsx/tests/data");

    let clean = s(&dir.path("clean.fods"));
    let sample = format!("{data}/sample.xlsx");
    let json = succeeds(
        grind(&[
            "--format", "json", "sheet", "import", &sample, &clean, "--strict",
        ]),
        &[],
    );
    assert_eq!(field(&json, "lossless"), "true");
    assert!(std::path::Path::new(&clean).exists());

    let lossy = s(&dir.path("pivoted.fods"));
    let pivoted = format!("{data}/corpus/document/pivot-table.xlsx");
    let output = grind(&[
        "--format", "json", "sheet", "import", &pivoted, &lossy, "--strict",
    ]);
    assert!(!output.status.success(), "a lossy strict import fails");
    let json = String::from_utf8(output.stdout).expect("utf-8");
    assert_eq!(field(&json, "written"), "false");
    assert!(json.contains("pivot table"), "and says why: {json}");
    assert!(!std::path::Path::new(&lossy).exists(), "and writes nothing");
}

/// An Excel workbook and a Word document export in one command, to the bytes that importing them
/// first gives.
#[test]
fn an_office_file_exports_as_its_import_does() {
    let dir = Sandbox::new("export-office");
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    // Named alike, for the title a PDF takes from its file.
    let direct = dir.path("direct");
    let first = dir.path("imported");
    std::fs::create_dir_all(&direct).unwrap();
    std::fs::create_dir_all(&first).unwrap();
    for (kind, sample, office, odf) in [
        ("sheet", "xlsx/tests/data/sample.xlsx", "a.xlsx", "a.fods"),
        (
            "sheet",
            "xlsx/tests/data/corpus/document/pivot-table.xlsx",
            "b.xlsx",
            "b.fods",
        ),
        ("text", "docx/tests/data/sample.docx", "c.docx", "c.fodt"),
        ("text", "docx/tests/data/picture.docx", "d.docx", "d.fodt"),
        (
            "text",
            "docx/tests/data/table-of-contents.docx",
            "e.docx",
            "e.fodt",
        ),
    ] {
        let office = direct.join(office);
        let odf = first.join(odf);
        std::fs::copy(format!("{root}/{sample}"), &office).unwrap();
        ok_top(&[kind, "import", &s(&office), &s(&odf)]);
        let plain = if kind == "sheet" {
            "export-csv"
        } else {
            "export-md"
        };
        assert_eq!(
            ok_top(&[kind, plain, &s(&office)]),
            ok_top(&[kind, plain, &s(&odf)]),
            "{sample} {plain}"
        );
        let pdf = |file: &Path| {
            let out = file.with_extension("pdf");
            ok_top(&[kind, "export-pdf", &s(file), &s(&out), "--bundled-fonts"]);
            std::fs::read(out).unwrap()
        };
        assert!(pdf(&office) == pdf(&odf), "{sample}");
        // Read and left alone.
        assert!(
            std::fs::read(&office).unwrap() == std::fs::read(format!("{root}/{sample}")).unwrap()
        );
    }
}

/// What an export's import lost is said beside the output, never in it, and `--strict` makes it the
/// failure.
#[test]
fn an_export_says_what_an_office_file_lost() {
    let dir = Sandbox::new("export-lossy");
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../xlsx/tests/data");
    let book = format!("{data}/corpus/document/pivot-table.xlsx");
    let said = grind(&["sheet", "export-csv", &book]);
    assert_eq!(said.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&said.stderr);
    assert!(stderr.contains("pivot table"), "{stderr}");
    assert!(!String::from_utf8_lossy(&said.stdout).contains("pivot table"));

    let json = grind(&["--format", "json", "sheet", "export-csv", &book]);
    assert!(json.stderr.is_empty(), "{json:?}");
    let report = String::from_utf8(json.stdout).unwrap();
    assert!(report.contains("\"lines\":["), "{report}");
    assert_eq!(field(&report, "lossless"), "false");

    let pdf = dir.path("book.pdf");
    let strict = grind(&[
        "--format",
        "json",
        "sheet",
        "export-pdf",
        &book,
        &s(&pdf),
        "--strict",
    ]);
    assert_eq!(strict.status.code(), Some(4), "{strict:?}");
    assert!(strict.stdout.is_empty(), "{strict:?}");
    let stderr = String::from_utf8_lossy(&strict.stderr);
    assert_eq!(field(&stderr, "kind"), "lossy", "{stderr}");
    assert!(!pdf.exists(), "and writes nothing");

    let clean = format!("{data}/sample.xlsx");
    let strict = grind(&["sheet", "export-csv", &clean, "--strict"]);
    assert_eq!(strict.status.code(), Some(0), "{strict:?}");
    assert!(strict.stderr.is_empty(), "{strict:?}");
}

/// Only what exports takes an Office file: a damaged one is unreadable, one of the other kind too,
/// and a command that saves refuses it and leaves it as it was.
#[test]
fn an_office_file_is_read_and_never_written() {
    let dir = Sandbox::new("export-office-refused");
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let sample = std::fs::read(format!("{data}/xlsx/tests/data/sample.xlsx")).unwrap();
    let damaged = dir.path("damaged.xlsx");
    std::fs::write(&damaged, &sample[..sample.len() / 2]).unwrap();
    let book = dir.path("book.xlsx");
    std::fs::write(&book, &sample).unwrap();
    let letter = format!("{data}/docx/tests/data/sample.docx");
    for args in [
        ["sheet", "export-csv", &s(&damaged)].as_slice(),
        &["sheet", "export-csv", &letter],
        &["text", "export-md", &s(&book)],
        &["sheet", "set", &s(&book), "A1", "1"],
        &["sheet", "recalc", &s(&book)],
    ] {
        let refused = grind(args);
        assert_eq!(refused.status.code(), Some(3), "{args:?}: {refused:?}");
    }
    assert!(std::fs::read(&book).unwrap() == sample);
}

/// `grind text import` (`doc/docx-import.md`): a Word document becomes an ODF text document
/// that every other verb reads. The vendored sample is the oracle's Word conversion of
/// `examples/sample-text.sh`'s own document, so what it holds is known without opening it.
#[test]
fn an_imported_word_document_arrives_with_its_structure() {
    let dir = Sandbox::new("import-docx");
    let doc = s(&dir.path("imported.fodt"));
    let sample = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../docx/tests/data/sample.docx"
    );
    let json = succeeds(
        grind(&[
            "--format", "json", "text", "import", sample, &doc, "--strict",
        ]),
        &["text", "import"],
    );
    assert_eq!(field(&json, "lossless"), "true");
    assert_eq!(field(&json, "tables"), "1");
    let outline = ok_top(&["text", "outline", &doc]);
    assert!(outline.contains("Field Notes"), "{outline}");
    // Never over the original: an existing output needs --force, and the input is untouched.
    let again = grind(&["text", "import", sample, &doc]);
    assert!(!again.status.success());
}

/// `grind text notes`: every footnote and endnote, where it is cited, its class, its mark and
/// its text.
#[test]
fn notes_lists_every_footnote_and_endnote() {
    let dir = Sandbox::new("notes");
    let doc = dir.path("notes.fodt");
    std::fs::write(
        &doc,
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text><text:p>intro</text:p><text:p>cited<text:note text:id="n1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>The source.</text:p></text:note-body></text:note> and<text:note text:id="e1" text:note-class="endnote"><text:note-citation>i</text:note-citation><text:note-body><text:p>Later.</text:p></text:note-body></text:note></text:p></office:text></office:body></office:document>"#,
    )
    .unwrap();
    let listed = ok_top(&["text", "notes", &s(&doc)]);
    assert_eq!(
        listed.lines().collect::<Vec<_>>(),
        [
            "p2+5\tfootnote\t1\tThe source.",
            "p2+10\tendnote\ti\tLater."
        ]
    );
}

/// A place in a note is its mark's place, a slash and the place in the note: the caret verbs edit
/// and read a note's text there, and a place with no mark is refused with the file untouched.
#[test]
fn the_caret_verbs_edit_a_note_through_its_mark() {
    let dir = Sandbox::new("note-edit");
    let doc = dir.path("notes.fodt");
    std::fs::write(
        &doc,
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text><text:p>cited<text:note text:id="n1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>The source.</text:p></text:note-body></text:note> here.</text:p></office:text></office:body></office:document>"#,
    )
    .unwrap();
    let doc = s(&doc);
    ok_top(&["text", "type", &doc, "p1+5/p1+4", "first "]);
    ok_top(&["text", "format", &doc, "p1+5/p1+4:p1+9", "--bold"]);
    ok_top(&["text", "split", &doc, "p1+5/p1+10"]);
    ok_top(&["text", "erase", &doc, "p1+5/p1+9:p1+10"]);
    assert_eq!(ok_top(&["text", "get", &doc, "p1+5/p2"]).trim(), "source.");
    assert!(ok_top(&["text", "format", &doc, "p1+5/p1+4:p1+9", "--show"]).contains("bold"));
    let listed = ok_top(&["text", "notes", &doc]);
    assert_eq!(listed.trim(), "p1+5\tfootnote\t1\tThe first source.");
    assert_eq!(ok_top(&["text", "get", &doc, "p1"]).trim(), "cited1 here.");
    let found = ok_top(&["text", "find", &doc, "source"]);
    assert_eq!(found.trim(), "p1+5/p2+0\tsource.");
    ok_top(&["text", "replace", &doc, "source", "origin"]);
    assert_eq!(ok_top(&["text", "get", &doc, "p1+5/p2"]).trim(), "origin.");
    ok_top(&["text", "type", &doc, "p1+5/p2+0", "Teh "]);
    let wrong = ok_top(&["text", "spell", &doc, "--language", "en-US"]);
    assert_eq!(wrong.trim(), "p1+5/p2+0\tTeh");
    ok_top(&["text", "correct", &doc, "p1+5/p2+0", "Teh", "The"]);
    assert_eq!(
        ok_top(&["text", "get", &doc, "p1+5/p2"]).trim(),
        "The origin."
    );
    ok_top(&["text", "type", &doc, "p1+5/p1+0", "I saw the the cat. "]);
    let flags = ok_top(&["text", "grammar", &doc]);
    assert!(
        flags.contains("p1+5/p1+9\tbuiltin:repeated-word\tgrammar\t the\t"),
        "{flags}"
    );
    ok_top(&["text", "note", &doc, "p1+0", "Opening."]);
    ok_top(&["text", "note", &doc, "p1+1", "Closing.", "--endnote"]);
    let listed = ok_top(&["text", "notes", &doc]);
    assert_eq!(
        listed
            .lines()
            .map(|l| l.split('\t').take(3).collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>(),
        ["p1+0 footnote 1", "p1+1 endnote i", "p1+7 footnote 2"],
        "{listed}"
    );
    let before = std::fs::read(&doc).unwrap();
    let refused = grind(&["text", "type", &doc, "p1+4/p1", "x"]);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("no footnote or endnote"),
        "{refused:?}"
    );
    assert_eq!(std::fs::read(&doc).unwrap(), before);
}

/// A spreadsheet is not a Word document, and the import says so rather than writing an empty one.
#[test]
fn a_workbook_is_refused_by_the_word_import() {
    let dir = Sandbox::new("import-docx-wrong");
    let out = s(&dir.path("out.fodt"));
    let book = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../xlsx/tests/data/sample.xlsx"
    );
    let refused = grind(&["text", "import", book, &out]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("not a Word document"));
    assert!(!std::path::Path::new(&out).exists());
}

/// `grind text inspect`: a caret, a half-bold span and a link, each with what applies to it.
#[test]
fn text_inspect_says_what_a_caret_or_a_span_is() {
    let dir = Sandbox::new("text-inspect");
    let d = s(&dir.path("note.fodt"));
    let text = |args: &[&str]| {
        let mut argv = vec!["text"];
        argv.extend_from_slice(args);
        succeeds(grind(&argv), &argv)
    };
    text(&["new", &d]);
    text(&["set", &d, "p1", "read the spec today"]);
    text(&["format", &d, "p1+0:p1+4", "--bold"]);
    text(&["link", &d, "p1+9:p1+13", "https://x.org"]);
    let caret = text(&["inspect", &d, "p1+2"]);
    assert!(
        caret.starts_with("subject\tcaret\nkind\tparagraph\n"),
        "{caret}"
    );
    assert!(caret.contains("bold\ton\n"), "{caret}");
    assert!(caret.contains("insert-table"), "{caret}");
    let span = text(&["inspect", &d, "p1+0:p1+8"]);
    for line in ["subject\ttext", "words\t2", "characters\t8", "bold\tmixed"] {
        assert!(span.lines().any(|l| l == line), "{line}: {span}");
    }
    let link = text(&["inspect", &d, "p1+10"]);
    assert!(link.contains("link\thttps://x.org\n"), "{link}");
    assert!(link.contains("remove-link"), "{link}");
}

/// `grind text link` — `App::set_link`, `link` and `link_at` from the outside — including the
/// first link in a document `text new` made, whose file declares no `xlink:` that a splice could
/// not add to the root.
#[test]
fn text_link_sets_shows_and_removes_a_link() {
    let dir = Sandbox::new("link");
    let doc = dir.path("note.fodt");
    let d = s(&doc);
    let text = |args: &[&str]| {
        let mut argv = vec!["text"];
        argv.extend_from_slice(args);
        succeeds(grind(&argv), &argv)
    };
    text(&["new", &d]);
    text(&["set", &d, "p1", "read the spec today"]);
    text(&["link", &d, "p1+9:p1+13", "https://x.org"]);
    assert!(
        std::fs::read_to_string(&doc)
            .unwrap()
            .contains("xmlns:xlink=")
    );
    assert_eq!(
        text(&["link", &d, "p1+11"]).trim(),
        "p1+9:p1+13\thttps://x.org"
    );
    assert_eq!(text(&["link", &d, "p1+0:p1+13"]).trim(), "", "half linked");
    assert_eq!(
        text(&["export-md", &d]).trim(),
        "read the [spec](https://x.org) today"
    );

    // Typed at the link's end, text is not part of it; typed as markdown, it is a link.
    text(&["type", &d, "p1+13", "!"]);
    text(&["type", &d, "p1+20", " [more](#top)", "--markdown"]);
    assert_eq!(
        text(&["export-md", &d]).trim(),
        "read the [spec](https://x.org)! today [more](#top)"
    );

    // At a caret: on a link it retargets the whole link, elsewhere it puts the target in;
    // removing at one takes the whole link.
    text(&["link", &d, "p1+10", "https://y.org"]);
    text(&["link", &d, "p1+0", "#top"]);
    assert_eq!(
        text(&["export-md", &d]).trim(),
        "[#top](#top)read the [spec](https://y.org)! today [more](#top)"
    );
    text(&["link", &d, "p1+15", "--remove"]);
    assert_eq!(
        text(&["export-md", &d]).trim(),
        "[#top](#top)read the spec! today [more](#top)"
    );
}

/// `sheet fit`: a column as wide as the text it has to hold — wider text, wider column — one whose
/// text runs on back at the default, an empty one left alone, and a named row given back to its
/// content; with no tracks, the whole sheet, where a height that suits its text stays.
#[test]
fn fit_sizes_columns_to_their_text_and_rows_to_their_content() {
    let dir = Sandbox::new("fit");
    let file = dir.path("book.fods");
    let f = s(&file);
    ok(&["new", &f]);
    ok(&["set", &f, "A1", "short"]);
    ok(&["set", &f, "A2", "1"]);
    ok(&["set", &f, "C1", "a label a good deal longer than that"]);
    ok(&["set", &f, "D1", "x"]);
    ok(&["set", &f, "F1", "a title free to run on across the sheet"]);
    ok(&["height", &f, "1:2", "2cm"]);
    ok(&["width", &f, "F", "5cm"]);

    ok(&["fit", &f, "A:F"]);
    let widths = ok(&["width", &f, "A:F"]);
    let mm = |col: &str| -> f64 {
        widths
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{col}\t")))
            .and_then(|w| w.strip_suffix("mm"))
            .unwrap_or_else(|| panic!("no width for {col} in {widths}"))
            .parse()
            .unwrap()
    };
    assert!(mm("C") > 2.0 * mm("A"), "{widths}");
    assert!(
        !widths.contains("B\t") && !widths.contains("E\t"),
        "an empty column keeps its width: {widths}"
    );
    assert!(
        !widths.contains("F\t"),
        "text free to run on needs no width of its own: {widths}"
    );
    assert_eq!(
        ok(&["height", &f, "1:2"]).lines().count(),
        2,
        "columns only"
    );

    ok(&["fit", &f, "2"]);
    assert_eq!(ok(&["height", &f, "1:2"]).lines().count(), 1);
    ok(&["fit", &f]);
    assert_eq!(
        ok(&["height", &f, "1:2"]),
        "1\t2cm\n",
        "the whole sheet keeps a height no wrapped text is cut or spread by"
    );
}

/// `grind diff` compares what two versions say: the edited cell apart from what it recomputed,
/// a block changed word by word, git's seven arguments, and `--exit-code` for scripts.
#[test]
fn diff_shows_what_changed_between_two_versions() {
    let dir = Sandbox::new("diff");
    let (before, after) = (dir.path("before.fods"), dir.path("after.fods"));
    let (b, a) = (s(&before), s(&after));
    ok(&["new", &b]);
    ok(&["set", &b, "A1", "2"]);
    ok(&["set", &b, "A2", "=[.A1]*2"]);
    ok(&["recalc", &b]);
    std::fs::copy(&before, &after).expect("copied");

    let untouched = std::fs::read(&before).expect("there");
    assert!(ok_top(&["diff", &b, &a]).contains("no differences"));
    ok(&["set", &a, "A1", "5", "--recalc"]);
    let shown = ok_top(&["diff", &b, &a]);
    assert!(shown.contains("~ A1: 2 → 5"), "{shown}");
    assert!(
        shown.contains("1 computed cell changed as a result: A2"),
        "{shown}"
    );

    let json = ok_top(&["--format", "json", "diff", &b, &a]);
    assert_eq!(field(&json, "same"), "false");
    assert!(json.contains("\"recomputed\":[{\"at\":\"A2\""), "{json}");

    // A diff is not a failure unless asked to be one, as with `git diff --exit-code`.
    assert!(!grind(&["diff", "--exit-code", &b, &a]).status.success());
    assert!(grind(&["diff", "--exit-code", &b, &b]).status.success());
    assert_eq!(
        std::fs::read(&before).expect("there"),
        untouched,
        "a diff writes nothing"
    );

    // Git passes a path, then the old file, hash and mode, then the new; `/dev/null` for a side
    // that does not exist.
    let git = ok_top(&[
        "diff",
        "--git",
        "book.fods",
        &b,
        "0000",
        "100644",
        &a,
        "1111",
        "100644",
    ]);
    assert!(git.starts_with("book.fods (spreadsheet)"), "{git}");
    assert!(git.contains("~ A1: 2 → 5"), "{git}");
    let added = ok_top(&[
        "diff",
        "--git",
        "book.fods",
        "/dev/null",
        ".",
        ".",
        &a,
        "1111",
        "100644",
    ]);
    assert!(added.contains("added: the whole document"), "{added}");

    // A text document, word by word.
    let (tb, ta) = (dir.path("before.fodt"), dir.path("after.fodt"));
    let (tb, ta) = (s(&tb), s(&ta));
    ok_top(&["text", "new", &tb]);
    ok_top(&["text", "set", &tb, "p1", "The quick brown fox."]);
    std::fs::copy(&tb, &ta).expect("copied");
    ok_top(&["text", "set", &ta, "p1", "The slow brown fox."]);
    let words = ok_top(&["diff", &tb, &ta]);
    assert!(
        words.contains("~ p1 paragraph: The [-quick-]{+slow+} brown fox."),
        "{words}"
    );

    // Two kinds of document are not two versions of one.
    assert!(!grind(&["diff", &b, &ta]).status.success());
}

/// `grind merge` (`doc/merge.md`): both versions' changes in one file, a clash written nowhere until
/// it is settled, and their file as it is when there is nothing to bring in.
#[test]
fn merge_brings_two_versions_together() {
    let dir = Sandbox::new("merge");
    let path = |name: &str| s(&dir.path(name));
    let (base, mine, theirs, out) = (
        path("base.fods"),
        path("mine.fods"),
        path("theirs.fods"),
        path("out.fods"),
    );
    ok(&["new", &base]);
    ok(&["set", &base, "A1", "2"]);
    ok(&["set", &base, "A2", "3"]);
    ok(&["set", &base, "A3", "=[.A1]+[.A2]"]);
    ok(&["recalc", &base]);
    for copy in [&mine, &theirs] {
        std::fs::copy(&base, copy).expect("copied");
    }
    ok(&["set", &mine, "A1", "20"]);
    ok(&["set", &theirs, "A2", "30"]);

    ok_top(&["--dry-run", "merge", &base, &mine, &theirs, "-o", &out]);
    assert!(!std::path::Path::new(&out).exists());
    ok_top(&["merge", &base, &mine, &theirs, "-o", &out]);
    assert_eq!(ok(&["view", &out, "A1:A3"]).trim(), "20\n30\n50");
    ok_top(&["merge", &base, &base, &theirs, "-o", &out]);
    assert_eq!(
        std::fs::read(&out).unwrap(),
        std::fs::read(&theirs).unwrap()
    );

    // Over one of its own inputs, as git asks for; a clash leaves it alone.
    ok(&["set", &theirs, "A1", "21", "--recalc"]);
    let before = std::fs::read(&mine).unwrap();
    let clash = grind(&["merge", &base, &mine, &theirs, "-o", &mine]);
    assert_eq!(clash.status.code(), Some(1));
    let said = String::from_utf8(clash.stdout).unwrap();
    assert!(said.contains("! Sheet1.A1: value"), "{said}");
    assert!(
        said.contains("mine: 20") && said.contains("theirs: 21"),
        "{said}"
    );
    assert_eq!(std::fs::read(&mine).unwrap(), before);
    let json = grind(&[
        "--format", "json", "merge", &base, &mine, &theirs, "-o", &mine,
    ]);
    let json = String::from_utf8(json.stdout).unwrap();
    assert_eq!(field(&json, "settled"), "false");
    ok_top(&[
        "merge", &base, &mine, &theirs, "-o", &mine, "--prefer", "theirs",
    ]);
    assert_eq!(ok(&["view", &mine, "A1:A3"]).trim(), "21\n30\n51");

    // A text document, and two kinds that are no versions of one.
    let (tb, tm, tt) = (path("b.fodt"), path("m.fodt"), path("t.fodt"));
    ok_top(&["text", "new", &tb]);
    ok_top(&["text", "set", &tb, "p1", "One."]);
    ok_top(&["text", "insert", &tb, "--text", "Two."]);
    for copy in [&tm, &tt] {
        std::fs::copy(&tb, copy).expect("copied");
    }
    ok_top(&["text", "set", &tm, "p1", "One, by me."]);
    ok_top(&["text", "set", &tt, "p2", "Two, by them."]);
    ok_top(&["merge", &tb, &tm, &tt, "-o", &tm]);
    let text = ok_top(&["text", "view", &tm]);
    assert!(
        text.contains("One, by me.") && text.contains("Two, by them."),
        "{text}"
    );
    assert!(
        !grind(&["merge", &base, &tm, &tt, "-o", &out])
            .status
            .success()
    );
}

/// The lines of its help, given to git: a branch merged through `grind merge`.
#[test]
fn git_merges_a_document_with_grind() {
    let dir = Sandbox::new("merge-driver");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(["-c", "commit.gpgsign=false"])
            .arg("-c")
            .arg(format!(
                "merge.grind.driver=\"{}\" merge %O %A %B -o %A",
                env!("CARGO_BIN_EXE_grind")
            ))
            .args(args)
            .current_dir(dir.path(""))
            .output()
    };
    if git(&["--version"]).is_err() {
        eprintln!("skipped: no git");
        return;
    }
    let done = |args: &[&str]| {
        let out = git(args).expect("git runs");
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    let book = s(&dir.path("book.ods"));
    ok(&["new", &book]);
    ok(&["set", &book, "A1", "1"]);
    std::fs::write(dir.path(".gitattributes"), "*.ods merge=grind\n").unwrap();
    done(&["init", "-q", "-b", "main"]);
    done(&["add", "."]);
    done(&["commit", "-qm", "base"]);
    done(&["checkout", "-qb", "other"]);
    ok(&["set", &book, "B1", "2"]);
    done(&["commit", "-qam", "theirs"]);
    done(&["checkout", "-q", "main"]);
    ok(&["set", &book, "C1", "3"]);
    done(&["commit", "-qam", "mine"]);
    done(&["merge", "-q", "--no-edit", "other"]);
    assert_eq!(ok(&["view", &book, "A1:C1"]).trim(), "1\t2\t3");

    // Both change one cell: git is told, and the file is still a document.
    done(&["checkout", "-qb", "third"]);
    ok(&["set", &book, "A1", "5"]);
    done(&["commit", "-qam", "five"]);
    done(&["checkout", "-q", "main"]);
    ok(&["set", &book, "A1", "6"]);
    done(&["commit", "-qam", "six"]);
    assert!(
        !git(&["merge", "-q", "--no-edit", "third"])
            .unwrap()
            .status
            .success()
    );
    assert_eq!(ok(&["view", &book, "A1"]).trim(), "6");
}

/// `grind calc` (`doc/calc.md`): one line prints a value, several print rows, stdin is lines, a
/// line that does not read is status 2, and `--save` writes a spreadsheet the other verbs read.
#[test]
fn calc_evaluates_lines_and_saves_them_as_a_spreadsheet() {
    assert_eq!(ok_top(&["calc", "1200 * 1.19"]), "1428\n");
    let rows = ok_top(&["calc", "vat = 0.19", "net = 1200", "net*(1+vat)", "#3/12"]);
    assert!(
        rows.contains("#4   #3/12") && rows.trim_end().ends_with("119"),
        "{rows}"
    );
    assert_eq!(ok_top(&["calc", "--locale", "de-DE", "1,5 * 2"]), "3\n");

    let refused = grind(&["calc", "1+", "2"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("line 1"));

    let mut child = Command::new(env!("CARGO_BIN_EXE_grind"))
        .arg("calc")
        .env("GRIND_LOCALE", "none")
        .env("GRIND_LANGUAGE", "en")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), b"2\n\n#1^10\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("1024"));

    let dir = Sandbox::new("calc");
    let book = dir.path("tape.fods");
    let extracted = ok_top(&[
        "calc",
        "1200",
        "#1 * 1.19",
        "--extract",
        "#2",
        "1.19",
        "rate",
        "--save",
        &s(&book),
    ]);
    assert!(extracted.contains("rate = 1.19"), "{extracted}");
    assert_eq!(
        ok(&["get", &s(&book), "B3", "--formula"]).trim(),
        "of:=[.B1]*rate"
    );
    assert_eq!(ok(&["get", &s(&book), "B3"]).trim(), "1428");
    // Not overwritten without --force, and a circle is not saved at all.
    assert_eq!(
        grind(&["calc", "1", "--save", &s(&book)]).status.code(),
        Some(1)
    );
    let circle = dir.path("circle.fods");
    assert_eq!(
        grind(&["calc", "#2", "#1", "--save", &s(&circle)])
            .status
            .code(),
        Some(1)
    );
    assert!(!circle.exists());
}

/// `grind calc --open`: a saved tape comes back as its lines, with lines added after it, and a
/// spreadsheet that is not one is status 3 with the reason.
#[test]
fn calc_opens_a_saved_tape_and_refuses_another_spreadsheet() {
    let dir = Sandbox::new("calc-open");
    let tape = dir.path("quote.ods");
    ok_top(&[
        "calc",
        "rent = 950 EUR",
        "fees = 12.5%",
        "rent * (1 + fees)",
        "--save",
        &s(&tape),
    ]);
    let rows = ok_top(&["calc", "--open", &s(&tape), "#3 * 12"]);
    assert!(rows.contains("#1   rent = 950 EUR"), "{rows}");
    assert!(rows.contains("#2   fees = 12.5%"), "{rows}");
    assert!(
        rows.contains("#4   #3*12") && rows.contains("12,825.00"),
        "{rows}"
    );

    let book = s(&dir.path("book.fods"));
    ok(&["new", &book]);
    ok(&["set", &book, "A1", "label"]);
    ok(&["set", &book, "B1", "1"]);
    ok(&["set", &book, "C1", "2"]);
    let refused = grind(&["calc", "--open", &book]);
    assert_eq!(refused.status.code(), Some(3));
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("not a tape: C1 holds something"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
}

/// The example tapes are tapes: each opens, and computes what `make.sh` wrote into it.
#[test]
fn the_example_tapes_open() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/tapes");
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "fods") {
            continue;
        }
        let rows = ok_top(&["calc", "--open", &s(&path)]);
        assert!(
            !rows.contains("#VALUE!") && !rows.contains("#NAME?"),
            "{}: {rows}",
            path.display()
        );
        seen += 1;
    }
    assert!(seen >= 5, "{seen} tapes in {}", dir.display());
}

#[test]
fn extract_moves_a_number_into_a_named_cell() {
    let dir = Sandbox::new("extract");
    let book = s(&dir.path("book.fods"));
    ok(&["new", &book]);
    ok(&["set", &book, "A1", "100"]);
    ok(&["set", &book, "B1", "=[.A1]*0.19"]);
    ok(&[
        "extract", &book, "B1", "0.19", "--to", "C1", "--name", "vat",
    ]);
    assert_eq!(
        ok(&["get", &book, "B1", "--formula"]).trim(),
        "of:=[.A1]*vat"
    );
    assert_eq!(ok(&["get", &book, "C1"]).trim(), "0.19");
    // C1 is taken now.
    assert!(
        !sheet(&["extract", &book, "B1", "100", "--to", "C1", "--name", "x"])
            .status
            .success()
    );
}

#[test]
fn a_search_lists_every_document_that_says_it() {
    let dir = Sandbox::new("search");
    std::fs::create_dir(dir.path("trip")).unwrap();
    let (sheet_file, letter) = (dir.path("trip/costs.fods"), dir.path("letter.fodt"));
    assert!(
        sheet(&["new", sheet_file.to_str().unwrap()])
            .status
            .success()
    );
    assert!(
        sheet(&["set", sheet_file.to_str().unwrap(), "B2", "Ferry"])
            .status
            .success()
    );
    assert!(
        grind(&["text", "new", letter.to_str().unwrap()])
            .status
            .success()
    );
    std::fs::write(dir.path("broken.fods"), "<office:document").unwrap();

    let out = grind(&["search", dir.0.to_str().unwrap(), "ferry"]);
    assert!(out.status.success(), "{out:?}");
    let said = String::from_utf8(out.stdout).unwrap();
    assert_eq!(said, "trip/costs.fods\tSheet1.B2\tFerry\n");
    let complaint = String::from_utf8(out.stderr).unwrap();
    assert!(
        complaint.contains("broken.fods was not searched"),
        "{complaint}"
    );

    let out = grind(&["search", dir.path("nowhere").to_str().unwrap(), "ferry"]);
    assert_eq!(out.status.code(), Some(3), "{out:?}");
}

/// `grind sheet filter` by a comparison, and what it refuses to lose.
#[test]
fn a_filter_compares_numbers() {
    let dir = Sandbox::new("filter-condition");
    let file = dir.path("book.fods");
    let f = s(&file);
    ok(&["new", &f]);
    let rows = [
        ("Who", "Amount"),
        ("Rent", "6000"),
        ("Food", "200"),
        ("Car", "1500"),
    ];
    for (row, (who, amount)) in rows.iter().enumerate() {
        ok(&["set", &f, &format!("A{}", row + 1), who]);
        ok(&["set", &f, &format!("B{}", row + 1), amount]);
    }
    ok(&["filter", &f, "A1:B4", "B>1000<5000"]);
    let shown = ok(&["filter", &f]);
    assert!(
        shown.contains("hides 2,3, where B > 1000 < 5000"),
        "{shown}"
    );
    ok(&["filter", &f, "A1:B4", "B<>1500", "A=Rent", "A=Car"]);
    let shown = ok(&["filter", &f]);
    assert!(shown.contains("hides 3,4, where B <> 1500"), "{shown}");
    // `=` first is the displayed text, whatever follows.
    ok(&["filter", &f, "A1:B4", "B=>1500"]);
    assert!(ok(&["filter", &f]).contains("hides 2,3,4"));
    for wrong in ["B>much", "B>", "B"] {
        let output = sheet(&["filter", &f, "A1:B4", wrong]);
        assert!(!output.status.success(), "{wrong}");
    }

    // A condition that is not read is said by the linter, and stays until it is cleared.
    ok(&["filter", &f, "A1:B4", "A=Food"]);
    let text = std::fs::read_to_string(&file).unwrap();
    let patterned = text.replacen("table:operator=\"=\"", "table:operator=\"begins-with\"", 1);
    assert_ne!(text, patterned);
    std::fs::write(&file, &patterned).unwrap();
    assert!(ok(&["lint", &f]).contains("unapplied-filter"));
    let output = sheet(&["filter", &f, "A1:B4", "B>1000"]);
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("column A"), "{said}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), patterned);
    ok(&["filter", &f, "A1:B4", "A=Food", "B<1000"]);
    assert!(ok(&["filter", &f]).contains("hides 2,4"));
}
