// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A command does not write over a document that a page of `grind serve` has open, and says so;
//! one that reads never minds, and a server that is gone holds nothing (`doc/server.md` §6).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Output, Stdio};

struct Served {
    dir: PathBuf,
    port: u16,
    server: Child,
    /// Held open: a server that cannot say its next line ends with a panic.
    _said: BufReader<ChildStderr>,
}

impl Served {
    fn start(dir: PathBuf) -> Served {
        let mut server = Command::new(env!("CARGO_BIN_EXE_grind"))
            .args(["serve", dir.to_str().unwrap(), "--port", "0"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(server.stderr.take().unwrap());
        let mut first = String::new();
        said.read_line(&mut first).unwrap();
        let port = first
            .rsplit_once("127.0.0.1:")
            .and_then(|(_, rest)| rest.trim().trim_end_matches('/').parse().ok())
            .unwrap_or_else(|| panic!("no port in {first:?}"));
        Served {
            dir,
            port,
            server,
            _said: said,
        }
    }

    /// The reply's status line and body, as the page would ask.
    fn ask(&self, line: &str) -> String {
        let port = self.port;
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "{line} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Grind-Request: 1\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        reply
    }

    fn id(&self) -> String {
        let listed = self.ask("GET /api/v1/docs");
        let (_, rest) = listed.split_once(r#""id":""#).unwrap();
        rest.split('"').next().unwrap().to_owned()
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn grind(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_grind"))
        .args(args)
        .env("GRIND_LOCALE", "none")
        .env("GRIND_LANGUAGE", "en")
        .output()
        .unwrap()
}

#[test]
fn a_command_refuses_to_write_an_open_document_until_it_is_closed_or_its_server_is_gone() {
    let dir = std::env::temp_dir().join(format!("grind-open-in-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("trip")).unwrap();
    let file = dir.join("trip/costs.fods");
    let path = file.to_str().unwrap();
    assert!(grind(&["sheet", "new", path]).status.success());

    let mut served = Served::start(dir);
    let id = served.id();
    let set = |value: &str| grind(&["sheet", "set", path, "A1", value]);
    assert!(set("1").status.success(), "listed, and open nowhere");

    let open = format!("/api/v1/docs/{id}/open?page=a");
    assert!(served.ask(&format!("PUT {open}")).contains(" 204 "));
    let before = std::fs::read(&file).unwrap();
    let refused = set("2");
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    let why = String::from_utf8(refused.stderr).unwrap();
    assert!(
        why.contains(&format!("http://127.0.0.1:{}/", served.port)) && why.contains("Close it"),
        "{why}"
    );
    // Every other way to the same file.
    for args in [
        &["meta", path, "--title", "Trip"][..],
        &["convert", path, path],
        &["sheet", "new", path, "--force"],
        &["calc", "1+1", "--save", path, "--force"],
        &["user-guide", path],
    ] {
        let out = grind(args);
        let why = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && why.contains("is open in the browser"),
            "{args:?}: {out:?}"
        );
    }
    assert_eq!(std::fs::read(&file).unwrap(), before);
    // Reading it, trying a change out, and writing another file are nobody's business.
    let copy = served.dir.join("copy.fods");
    for args in [
        &["sheet", "get", path, "A1"][..],
        &["info", path],
        &["--dry-run", "sheet", "set", path, "A1", "2"],
        &["convert", path, copy.to_str().unwrap()],
    ] {
        let out = grind(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    assert!(served.ask(&format!("DELETE {open}")).contains(" 204 "));
    assert!(set("3").status.success(), "closed in the page");

    // Killed with the document open: the note is still there and holds nothing.
    assert!(served.ask(&format!("PUT {open}")).contains(" 204 "));
    assert!(!set("4").status.success());
    served.server.kill().unwrap();
    served.server.wait().unwrap();
    assert!(served.dir.join(".grind/open").join(&id).exists());
    let after = set("5");
    assert!(after.status.success(), "{after:?}");
}

/// `cli/src/write.rs` is the one place that asks, so nothing else may write a file: what is
/// listed here writes no document, or asks on the line before.
#[test]
fn every_write_of_the_cli_asks_first() {
    const ALLOWED: &[(&str, &str)] = &[
        ("calc.rs", "tape.save(path, crate::in_doubt())"),
        ("init.rs", "std::fs::write(&target, &file.content)"),
        ("main.rs", "grind_core::atomic::write(path, session)"),
        ("text.rs", "exported.save(path)?;"),
    ];
    let mut left = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    let mut found = Vec::new();
    while let Some(path) = left.pop() {
        if path.is_dir() {
            left.extend(
                std::fs::read_dir(path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name == "write.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let shipped = text.split("#[cfg(test)]").next().unwrap();
        for line in shipped.lines().map(str::trim) {
            let writes = [
                "atomic::write(",
                "fs::write(",
                ".save_file(",
                ".save(path",
                "File::create(",
            ];
            if writes.iter().any(|call| line.contains(call))
                && !ALLOWED
                    .iter()
                    .any(|(file, call)| *file == name && line.starts_with(call))
            {
                found.push(format!("{name}: {line}"));
            }
        }
    }
    assert!(found.is_empty(), "write through `crate::write`: {found:#?}");
}

/// A page that listens (`GET api/v1/events`) does not keep the server from ending.
#[cfg(unix)]
#[test]
fn a_server_with_a_page_listening_ends_when_told_to() {
    let dir = std::env::temp_dir().join(format!("grind-listening-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut served = Served::start(dir);
    let mut stream = TcpStream::connect(("127.0.0.1", served.port)).unwrap();
    let port = served.port;
    write!(
        stream,
        "GET /api/v1/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
    )
    .unwrap();
    let mut first = [0; 8];
    stream.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"HTTP/1.1");
    let pid = served.server.id().to_string();
    assert!(Command::new("kill").arg(&pid).status().unwrap().success());
    let began = std::time::Instant::now();
    while served.server.try_wait().unwrap().is_none() {
        assert!(began.elapsed().as_secs() < 5, "still running");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // And the page is told, which is how its browser knows to ask again.
    let _ = stream.read_to_end(&mut Vec::new());
}
