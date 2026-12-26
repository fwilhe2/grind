// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The server on a real socket: loopback, and an answer over it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;

/// A server on a free port over an empty directory, and what was asked of it.
struct Running {
    dir: PathBuf,
    port: u16,
}

impl Running {
    fn start(name: &str, anonymous: bool, history: bool) -> Running {
        Running::start_behind(name, anonymous, history, None)
    }

    fn start_behind(
        name: &str,
        anonymous: bool,
        history: bool,
        user_header: Option<&str>,
    ) -> Running {
        let dir = std::env::temp_dir().join(format!("grind-listen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let options = grind_server::Options {
            dir: dir.clone(),
            port: 0,
            page: None,
            hosts: Vec::new(),
            anonymous,
            history,
            user_header: user_header.map(str::to_owned),
        };
        std::thread::spawn(move || grind_server::serve(options, |port| tx.send(port).unwrap()));
        let port = rx.recv().unwrap();
        Running { dir, port }
    }

    /// The whole reply to a request that says its body is `length` long and sends `body`.
    fn ask(&self, line: &str, length: u64, body: &[u8]) -> String {
        self.send(line, &format!("Content-Length: {length}"), body)
    }

    fn send(&self, line: &str, header: &str, body: &[u8]) -> String {
        let port = self.port;
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        assert!(stream.local_addr().unwrap().ip().is_loopback());
        write!(
            stream,
            "{line} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Grind-Request: 1\r\n{header}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        stream.write_all(body).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).unwrap();
        String::from_utf8_lossy(&reply).into_owned()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn it_listens_on_loopback_and_answers() {
    let server = Running::start("answers", false, false);
    let reply = server.ask("GET /api/v1/hello", 0, b"");
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert!(reply.contains("\"protocol\":2"), "{reply}");
    assert!(reply.contains("X-Frame-Options: DENY"), "{reply}");
}

#[test]
fn a_body_past_the_largest_is_not_taken() {
    let server = Running::start("large", false, false);
    let largest = 64 * 1024 * 1024;
    let line = "POST /api/v1/docs?name=a.fods";
    let over = server.ask(line, largest + 1, b"x");
    assert!(over.starts_with("HTTP/1.1 413"), "{over}");
    let within = server.ask(line, largest, b"x");
    assert!(!within.starts_with("HTTP/1.1 413"), "{within}");
}

/// Requests that never finish take up the places there are, and give them back.
#[test]
fn more_requests_at_once_than_there_is_place_for_are_told_so() {
    let server = Running::start("ceiling", false, false);
    let mut unfinished = Vec::new();
    // More than there is place for: one that is refused must not hold up the others.
    for _ in 0..160 {
        let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        write!(
            stream,
            "POST /api/v1/docs?name=a.fods HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 5000\r\n\r\n"
        )
        .unwrap();
        unfinished.push(stream);
    }
    // Each is taken up in its own time, and a connection may be queued behind one of them, so what
    // is asked for is the answer in the end.
    let answers = |status: &str| {
        (0..100).any(|_| {
            let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
            let patience = std::time::Duration::from_millis(200);
            stream.set_read_timeout(Some(patience)).unwrap();
            stream
                .write_all(b"GET /api/v1/hello HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .unwrap();
            let mut start = [0; 12];
            stream.read_exact(&mut start).is_ok()
                && start == *format!("HTTP/1.1 {status}").as_bytes()
        })
    };
    assert!(answers("503"));
    drop(unfinished);
    assert!(answers("200"));
}

/// A body that does not say how long it is is counted as it comes.
#[test]
fn a_body_of_unsaid_length_is_counted() {
    let server = Running::start("chunked", false, false);
    let largest = 64 * 1024 * 1024;
    let status = |length: usize| {
        let mut body = format!("{length:x}\r\n").into_bytes();
        body.resize(body.len() + length, b'x');
        body.extend(b"\r\n0\r\n\r\n");
        let line = "POST /api/v1/docs?name=a.fods";
        let reply = server.send(line, "Transfer-Encoding: chunked", &body);
        reply[..12].to_owned()
    };
    assert_eq!(status(largest), "HTTP/1.1 422");
    assert_eq!(status(largest + 1), "HTTP/1.1 413");
}

/// Started to save anonymously and to keep a history, it does both.
#[test]
fn a_save_is_scrubbed_and_kept() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("no git: skipped");
        return;
    }
    let server = Running::start("options", true, true);
    let document = r#"<?xml version="1.0"?><office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text"><office:meta><dc:creator>Somebody</dc:creator></office:meta><office:body><office:text><text:p>Hello</text:p></office:text></office:body></office:document>"#;
    let reply = server.ask(
        "POST /api/v1/docs?name=a.fodt",
        document.len() as u64,
        document.as_bytes(),
    );
    assert!(reply.starts_with("HTTP/1.1 201"), "{reply}");
    let kept = std::fs::read_to_string(server.dir.join("a.fodt")).unwrap();
    assert!(
        kept.contains("Hello") && !kept.contains("Somebody"),
        "{kept}"
    );
    let hello = server.ask("GET /api/v1/hello", 0, b"");
    assert!(hello.contains("\"history\""), "{hello}");
    assert!(server.dir.join(".git").is_dir());
}

/// The header reaches the check as the socket brought it, each copy of it.
#[test]
fn a_write_is_its_users_over_the_socket() {
    let server = Running::start_behind("user", false, false, Some("Remote-User"));
    let line = "POST /api/v1/docs?name=a.fods";
    let status = |header: &str| server.send(line, header, b"")[..12].to_owned();
    assert_eq!(status("Content-Length: 0"), "HTTP/1.1 403");
    // Past the check, where an empty body is no document.
    assert_eq!(
        status("Content-Length: 0\r\nremote-user: anna"),
        "HTTP/1.1 422"
    );
    assert_eq!(
        status("Content-Length: 0\r\nRemote-User: anna\r\nRemote-User: ben"),
        "HTTP/1.1 403"
    );
    let hello = server.send("GET /api/v1/hello", "Remote-User: anna", b"");
    assert!(hello.contains(r#""user":"anna""#), "{hello}");
}

#[test]
fn a_header_that_carries_no_name_starts_no_server() {
    for header in ["", "Remote User", "Remote-User:", "authorization", "Cookie"] {
        let options = grind_server::Options {
            dir: std::env::temp_dir(),
            port: 0,
            page: None,
            hosts: Vec::new(),
            anonymous: false,
            history: false,
            user_header: Some(header.to_owned()),
        };
        let refused = grind_server::serve(options, |_| panic!("{header:?} was taken"));
        assert!(refused.unwrap_err().contains(header));
    }
}

/// The stream says what happens as it happens, and other requests are answered beside it.
#[test]
fn what_happens_is_told_while_it_happens() {
    let server = Running::start("events", false, false);
    let listen = |version: &str| {
        let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        write!(
            stream,
            "GET /api/v1/events {version}\r\nHost: 127.0.0.1:{}\r\n\r\n",
            server.port
        )
        .unwrap();
        let mut lines = BufReader::new(stream).lines().map(Result::unwrap);
        let head: Vec<String> = lines.by_ref().take_while(|line| !line.is_empty()).collect();
        assert_eq!(head[0], "HTTP/1.1 200 OK");
        (head, lines)
    };
    let (head, mut lines) = listen("HTTP/1.1");
    let (old_head, mut old_lines) = listen("HTTP/1.0");
    assert!(
        head.contains(&"Transfer-Encoding: chunked".to_owned()),
        "{head:?}"
    );
    assert!(
        old_head.contains(&"Connection: close".to_owned()),
        "{old_head:?}"
    );
    let document = std::fs::read("../sheet/tests/data/kb/minimal-with-styles.fods").unwrap();
    let line = "POST /api/v1/docs?name=a.fods";
    let made = server.ask(line, document.len() as u64, &document);
    assert!(made.starts_with("HTTP/1.1 201"), "{made}");
    let data = lines.find(|line| line.starts_with("data: ")).unwrap();
    assert!(data.contains(r#""what":"created""#), "{data}");
    assert_eq!(old_lines.next().unwrap(), data, "with no chunk around it");
}
