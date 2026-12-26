// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind-tui` killed after an edit, and the work found again by the next one. It runs in a
//! terminal of its own, which `script` (util-linux) makes.

#![cfg(target_os = "linux")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

const LONG: Duration = Duration::from_secs(30);

struct Session {
    script: Child,
    keys: ChildStdin,
    home: PathBuf,
    answered: usize,
}

impl Session {
    /// `grind-tui` with `argument`, its state under `home` and what it draws in `home/screen`.
    fn start(home: &Path, argument: &str) -> Session {
        let _ = fs::remove_file(home.join("pid"));
        let grind = env!("CARGO_BIN_EXE_grind-tui");
        let line = format!(
            "stty rows 40 cols 120; echo $$ > pid.new; mv pid.new pid; exec '{grind}' {argument}"
        );
        let screen = fs::File::create(home.join("screen")).unwrap();
        let mut script = Command::new("script")
            .args(["-qefc", &line, "/dev/null"])
            .current_dir(home)
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm-256color")
            .env("HOME", home)
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .stdin(Stdio::piped())
            .stdout(screen)
            .stderr(Stdio::null())
            .spawn()
            .expect("`script`, of util-linux, is there");
        let keys = script.stdin.take().unwrap();
        Session {
            script,
            keys,
            home: home.to_path_buf(),
            answered: 0,
        }
    }

    fn press(&mut self, keys: &str) {
        self.keys.write_all(keys.as_bytes()).unwrap();
        self.keys.flush().unwrap();
    }

    /// Wait until `what` was drawn, answering as a terminal does when asked where its cursor is.
    fn shows(&mut self, what: &str) {
        let screen = self.home.join("screen");
        let began = Instant::now();
        loop {
            let drawn = String::from_utf8_lossy(&fs::read(&screen).unwrap()).into_owned();
            while self.answered < drawn.matches("\x1b[6n").count() {
                self.press("\x1b[1;1R");
                self.answered += 1;
            }
            if drawn.contains(what) {
                return;
            }
            assert!(began.elapsed() < LONG, "{what} in {drawn:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn kill(mut self) {
        let pid = fs::read_to_string(self.home.join("pid")).unwrap();
        let killed = Command::new("kill").args(["-9", pid.trim()]).status();
        assert!(killed.unwrap().success());
        self.script.wait().unwrap();
    }

    fn quit(mut self) {
        self.press(":q\r");
        self.script.wait().unwrap();
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < LONG, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn copies(home: &Path) -> usize {
    let files = fs::read_dir(home.join("state/grind/recovery"));
    let copy = |path: PathBuf| path.extension().is_some_and(|kind| kind == "copy");
    let files = files.into_iter().flatten().flatten();
    files.filter(|file| copy(file.path())).count()
}

fn home(name: &str) -> PathBuf {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    home
}

#[test]
fn a_spreadsheet_killed_after_an_edit_comes_back() {
    let home = home("recovery-sheet");
    let app = grind_sheet::App::new();
    let file = home.join("Plan.fods");
    app.save_file(&file, grind_core::Form::Flat).unwrap();
    let before = fs::read(&file).unwrap();

    let mut first = Session::start(&home, "Plan.fods");
    first.shows("Plan.fods");
    first.press("i4711\r");
    until("a copy", || copies(&home) == 1);
    first.kill();
    assert_eq!(fs::read(&file).unwrap(), before, "the file is as it was");

    let mut second = Session::start(&home, "Plan.fods");
    second.shows("unsaved work on this file");
    second.quit();
    assert_eq!(copies(&home), 1, "looking at the file loses nothing");

    let mut third = Session::start(&home, "");
    third.shows("Unsaved work");
    third.press("\r");
    third.shows("recovered");
    third.press(":w\r");
    until("no copy", || copies(&home) == 0);
    third.quit();
    assert!(
        String::from_utf8(fs::read(&file).unwrap())
            .unwrap()
            .contains("4711")
    );
    let folder = fs::read_dir(home.join("state/grind/recovery")).unwrap();
    assert_eq!(folder.count(), 0);
}

#[test]
fn a_text_document_no_file_holds_comes_back() {
    let home = home("recovery-text");
    let mut first = Session::start(&home, "--text");
    first.shows("untitled");
    first.press("ikept words");
    until("a copy", || copies(&home) == 1);
    first.kill();

    let mut second = Session::start(&home, "");
    second.shows("Unsaved work");
    second.press("\r");
    second.shows("recovered");
    second.press(":w kept.fodt\r");
    until("the file, and no copy", || {
        home.join("kept.fodt").exists() && copies(&home) == 0
    });
    second.quit();
    assert!(
        fs::read_to_string(home.join("kept.fodt"))
            .unwrap()
            .contains("kept")
    );
}

/// Leaving without saving was a decision, so nothing is offered afterwards.
#[test]
fn work_given_up_is_not_offered() {
    let home = home("recovery-discarded");
    let mut session = Session::start(&home, "--sheet");
    session.shows("untitled");
    session.press("i4711\r");
    until("a copy", || copies(&home) == 1);
    session.press(":q!\r");
    session.script.wait().unwrap();
    assert_eq!(copies(&home), 0);
}
