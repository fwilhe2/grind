// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind settings` and the file and variables behind it (`doc/settings.md`): what each command
//! follows, what a setting that cannot be read does to it, and that the documentation's table is
//! the core's list.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("grind-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config/grind")).expect("sandbox");
        Home(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }

    fn file(&self) -> PathBuf {
        self.0.join("config/grind/settings.kdl")
    }

    /// The binary with only these variables set, and no account name to find.
    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_grind"))
            .args(args)
            .env_clear()
            .envs(std::env::var_os("SystemRoot").map(|root| ("SystemRoot", root)))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .envs(env.iter().copied())
            .output()
            .expect("the binary runs")
    }

    fn ok(&self, args: &[&str], env: &[(&str, &str)]) -> String {
        let output = self.run(args, env);
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).expect("utf-8")
    }

    /// What it says on standard error, having ended with `status`.
    fn refused(&self, status: i32, args: &[&str], env: &[(&str, &str)]) -> String {
        let output = self.run(args, env);
        assert_eq!(output.status.code(), Some(status), "{args:?}: {output:?}");
        String::from_utf8(output.stderr).expect("utf-8")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_list_says_where_each_value_comes_from() {
    let home = Home::new("settings-list");
    home.ok(&["settings", "set", "spelling.text", "de"], &[]);
    let env = [("GRIND_VIEW_FIT_ON_OPEN", "on"), ("LANG", "de_DE.UTF-8")];
    let list = home.ok(&["settings"], &env);
    let file = home.file().display().to_string();
    for line in [
        "language\tde\tLANG".to_owned(),
        "locale\tde-DE\tLANG".to_owned(),
        "identity.name\t\tdefault".to_owned(),
        "spelling.spreadsheet\tauto\tdefault".to_owned(),
        format!("spelling.text\tde\t{file}"),
        "view.fit-on-open\ton\tGRIND_VIEW_FIT_ON_OPEN".to_owned(),
    ] {
        assert!(list.lines().any(|one| one == line), "{line}: {list}");
    }
    let json = home.ok(&["--format", "json", "settings"], &env);
    let json: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert_eq!(json["settings"][1]["key"], "locale");
    assert_eq!(json["settings"][1]["value"][0], "de-DE");
    assert_eq!(json["settings"][1]["variable"], "GRIND_LOCALE");
}

#[test]
fn a_new_document_follows_the_locale_in_force() {
    let home = Home::new("settings-locale");
    let german = [("LANG", "de_DE.UTF-8")];
    let book = home.path("book.fods");
    let born = |env: &[(&str, &str)]| {
        home.ok(&["sheet", "new", &book, "--force"], env);
        let said = home.ok(&["sheet", "locale", &book], &[]);
        said.split('\t').next().unwrap_or_default().to_owned()
    };
    assert_eq!(born(&[]), "none");
    assert_eq!(born(&german), "de-DE");
    home.ok(&["settings", "set", "locale", "fr-FR"], &[]);
    assert_eq!(born(&german), "fr-FR");
    assert_eq!(born(&[("GRIND_LOCALE", "it-IT")]), "it-IT");
    home.ok(&["settings", "set", "locale", "none"], &[]);
    assert_eq!(born(&german), "none");
    home.ok(&["settings", "unset", "locale"], &[]);
    assert_eq!(born(&german), "de-DE");
}

/// A name that says nothing gets the form the setting chooses; one that says, or a file already
/// there, decides whatever the setting.
#[test]
fn a_new_document_is_written_in_the_form_chosen_where_its_name_does_not_say() {
    let home = Home::new("settings-form");
    let is_package = |path: &str| std::fs::read(path).expect("written").starts_with(b"PK");
    let package = [("GRIND_DOCUMENT_FORM", "package")];
    let (book, other) = (home.path("book"), home.path("other"));
    home.ok(&["sheet", "new", &book], &[]);
    assert!(!is_package(&book), "flat by default");
    home.ok(&["sheet", "new", &other], &package);
    assert!(is_package(&other));
    home.ok(&["sheet", "set", &book, "A1", "1"], &package);
    assert!(!is_package(&book), "a file there keeps its form");
    home.ok(&["settings", "set", "document-form", "package"], &[]);
    let (note, named) = (home.path("note"), home.path("named.fodt"));
    home.ok(&["text", "new", &note], &[]);
    assert!(is_package(&note));
    home.ok(&["text", "new", &named], &[]);
    assert!(!is_package(&named), "the name decides");
    let copy = home.path("copy");
    home.ok(
        &["convert", &named, &copy],
        &[("GRIND_DOCUMENT_FORM", "flat")],
    );
    assert!(!is_package(&copy), "the variable outranks the file");
}

#[test]
fn the_checkers_follow_their_settings() {
    let home = Home::new("settings-checkers");
    let text = home.path("he.fodt");
    home.ok(&["text", "new", &text], &[]);
    home.ok(&["text", "type", &text, "p1", "The the dog is wrogn."], &[]);
    let grammar = ["text", "grammar", text.as_str()];
    assert!(home.ok(&grammar, &[]).contains("builtin:repeated-word"));
    let rule = "builtin:repeated-word";
    home.ok(&["settings", "set", "grammar.ignore", rule], &[]);
    assert_eq!(home.ok(&grammar, &[]), "");
    // The variable's list replaces the file's.
    let env = [("GRIND_GRAMMAR_IGNORE", "builtin:a-an,builtin:double-space")];
    assert!(home.ok(&grammar, &env).contains(rule));

    let lint = ["text", "lint", text.as_str()];
    assert!(home.ok(&lint, &[]).contains("misspelt"));
    let off = [("GRIND_SPELLING_TEXT", "off")];
    assert!(!home.ok(&lint, &off).contains("misspelt"));
    let sheets = [("GRIND_SPELLING_SPREADSHEET", "off")];
    assert!(home.ok(&lint, &sheets).contains("misspelt"));
}

#[test]
fn a_setting_that_cannot_be_read_ends_a_command_and_names_its_place() {
    let home = Home::new("settings-invalid");
    let calc = ["calc", "1+1"];
    let said = home.refused(1, &calc, &[("GRIND_LOCALE", "nonsense!")]);
    assert!(said.starts_with("grind: GRIND_LOCALE: "), "{said}");
    let said = home.refused(1, &calc, &[("GRIND_SPELLING_TEXT", "klingon")]);
    assert!(said.contains("GRIND_SPELLING_TEXT") && said.contains("dictionary"));

    let broken = "identity {\n    anonymous yes\n}\n";
    std::fs::write(home.file(), broken).expect("write");
    let said = home.refused(1, &calc, &[]);
    assert!(said.contains("settings.kdl:2: "), "{said}");
    // The command that mends it runs, and its list says what is wrong and what is done until then.
    let output = home.run(&["settings"], &[]);
    assert_eq!(output.status.code(), Some(4));
    let list = String::from_utf8_lossy(&output.stdout);
    assert!(list.contains("identity.anonymous\ton\t"), "{list}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("settings.kdl:2: "));
    home.refused(1, &["settings", "get", "identity.anonymous"], &[]);
    home.ok(&["settings", "set", "identity.anonymous", "off"], &[]);
    home.ok(&calc, &[]);

    std::fs::write(home.file(), "locale {").expect("write");
    home.refused(1, &["settings", "set", "locale", "de-DE"], &[]);
    let kept = std::fs::read_to_string(home.file()).expect("read");
    assert_eq!(kept, "locale {");
}

#[test]
fn set_says_what_is_wrong_and_what_still_decides() {
    let home = Home::new("settings-set");
    let said = home.refused(1, &["settings", "set", "identity.anonymos", "on"], &[]);
    assert!(said.contains("did you mean identity.anonymous?"), "{said}");
    home.refused(1, &["settings", "set", "spelling.text", "klingon"], &[]);
    assert!(!home.file().exists());
    let dry = ["--dry-run", "settings", "set", "locale", "de-DE"];
    assert!(home.ok(&dry, &[]).starts_with("locale\tde-DE\t"));
    assert!(!home.file().exists());

    let env = [("GRIND_LOCALE", "fr-FR")];
    let output = home.run(&["settings", "set", "locale", "de-DE"], &env);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && said.contains("GRIND_LOCALE is set"));
    assert_eq!(home.ok(&["settings", "get", "locale"], &[]), "de-DE\n");
}

#[test]
fn names_that_are_no_settings_are_pointed_out() {
    let home = Home::new("settings-unknown");
    std::fs::write(home.file(), "identity { anonymos on }\n").expect("write");
    let output = home.run(&["settings"], &[("GRIND_ANONYMOUS", "on")]);
    assert!(output.status.success(), "a newer grind may know it");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("did you mean identity.anonymous?"), "{said}");
    assert!(said.contains("did you mean GRIND_IDENTITY_ANONYMOUS?"));
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

#[test]
fn the_documentations_table_is_the_list() {
    let doc = std::fs::read_to_string(root().join("doc/settings.md")).expect("doc/settings.md");
    let rows: Vec<&str> = doc
        .lines()
        .filter(|line| line.contains("| `GRIND_"))
        .collect();
    let wanted: Vec<String> = grind_core::SETTINGS
        .iter()
        .map(|setting| {
            let default = match setting.default {
                "" => "none".to_owned(),
                default => format!("`{default}`"),
            };
            format!(
                "| `{}` | `{}` | {} | {default} | {} |",
                setting.key,
                setting.variable(),
                setting.takes.says(),
                setting.about
            )
        })
        .collect();
    assert_eq!(rows, wanted);
}

/// A settings variable is read by the core and nothing else: no script, container or build step
/// uses the name for something of its own.
#[test]
fn no_settings_variable_is_used_for_anything_else() {
    let listed = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(root())
        .output()
        .expect("git");
    if !listed.status.success() {
        eprintln!("skipping: not a git checkout");
        return;
    }
    let variables: Vec<String> = grind_core::SETTINGS
        .iter()
        .map(grind_core::Setting::variable)
        .collect();
    let (mut seen, mut wrong) = (0, Vec::new());
    for name in String::from_utf8_lossy(&listed.stdout).split('\0') {
        let Ok(text) = std::fs::read_to_string(root().join(name)) else {
            continue;
        };
        seen += 1;
        for variable in &variables {
            // Handing it on under its own name to a grind that is started is no
            // use of it.
            let handed_on = format!("{variable}=\\${{{variable}:-}}");
            let text = text.replace(&handed_on, "");
            for read in [
                format!("${{{variable}"),
                format!("${variable}"),
                format!("var(\"{variable}\""),
                format!("var_os(\"{variable}\""),
                format!("env!(\"{variable}\""),
            ] {
                if text.contains(&read) {
                    wrong.push(format!("{name}: {read}"));
                }
            }
        }
    }
    assert!(seen > 500, "read {seen} files");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The help and the messages follow the setting, its variable and the system; JSON never does.
#[test]
fn the_command_line_speaks_the_language_asked_for() {
    let home = Home::new("settings-language");
    let missing = |env: &[(&str, &str)], json: bool| {
        let format = if json { "json" } else { "text" };
        let out = home.run(&["--format", format, "info", "gone.fods"], env);
        assert_eq!(out.status.code(), Some(3));
        String::from_utf8(out.stderr).unwrap()
    };
    let german = [("GRIND_LANGUAGE", "de")];
    assert!(missing(&[], false).starts_with("grind: cannot read gone.fods: "));
    assert!(missing(&german, false).starts_with("grind: gone.fods kann nicht gelesen werden: "));
    assert!(missing(&german, true).contains("cannot read gone.fods"));
    assert!(missing(&[("LANG", "de_AT.UTF-8")], false).contains("kann nicht"));
    assert!(missing(&[("LANG", "fr_FR.UTF-8")], false).contains("cannot read"));

    let help = home.ok(&["sheet", "sort", "-h"], &german);
    let at = |text: &str| help.find(text).unwrap_or_else(|| panic!("{text}: {help}"));
    assert!(at("Aufruf: grind sheet sort") < at("Argumente:"));
    assert!(at("<FILE> ") < at("<RANGE> ") && at("<RANGE> ") < at("[KEYS]... "));
    assert!(at("Optionen:") < at("Hilfe ausgeben"));
    for english in ["Usage:", "Arguments:", "Options:", "Print help"] {
        assert!(!help.contains(english), "{english}: {help}");
    }
    let settings = home.ok(&["settings", "--help"], &german);
    assert!(
        settings.contains("on oder off; ohne Angabe off"),
        "{settings}"
    );
    home.ok(&["settings", "set", "language", "de"], &[]);
    assert!(missing(&[], false).contains("kann nicht"));
    // Every verb and flag is the same in both.
    home.ok(&["sheet", "new", &home.path("book.fods")], &german);

    let version = |name: &str, width: Option<&str>| {
        let path = home.path(name);
        match width {
            None => {
                home.ok(&["text", "new", &path], &[]);
                home.ok(
                    &["text", "table", &path, "--rows", "1", "--columns", "3"],
                    &[],
                );
            }
            Some(width) => {
                std::fs::copy(home.path("base.fodt"), &path).unwrap();
                home.ok(&["text", "table-width", &path, "p2", "1", width], &[]);
            }
        }
        path
    };
    let [base, mine, theirs] = [
        ("base", None),
        ("mine", Some("3cm")),
        ("theirs", Some("4cm")),
    ]
    .map(|(name, width)| version(&format!("{name}.fodt"), width));
    // The clash leaves it unwritten.
    let out = home.path("out.fodt");
    let merged = |env: &[(&str, &str)]| {
        let args = [
            "--format", "json", "merge", &base, &mine, &theirs, "-o", &out,
        ];
        String::from_utf8(home.run(&args, env).stdout).unwrap()
    };
    let english = merged(&[("GRIND_LANGUAGE", "en")]);
    assert!(english.contains("column widths"), "{english}");
    assert_eq!(merged(&german), english);
}
