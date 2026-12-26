// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The server in-process: requests in, responses out, no socket.

use std::path::{Path, PathBuf};
use std::process::Command;

use grind_server::Server;
use grind_server::http::{Request, Response};
use serde_json::Value;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("grind-server-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn data(path: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)).unwrap()
}

fn get(path: &str) -> Request {
    Request::new("GET", path).with_header("Host", "127.0.0.1:8080")
}

/// A request as the page sends one.
fn send(method: &str, path: &str) -> Request {
    Request::new(method, path)
        .with_header("Host", "127.0.0.1:8080")
        .with_header("X-Grind-Request", "1")
}

fn json(response: &Response) -> Value {
    serde_json::from_slice(&response.body).unwrap_or(Value::Null)
}

fn docs(server: &Server) -> Vec<Value> {
    json(&server.handle(&get("/api/v1/docs")))["docs"]
        .as_array()
        .unwrap()
        .clone()
}

fn id_of(server: &Server, name: &str) -> String {
    docs(server)
        .iter()
        .find(|d| d["name"] == name)
        .unwrap_or_else(|| panic!("{name} is not listed"))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// What the page does: open the bytes, type into A1, save in the same form.
fn edit_a1(bytes: &[u8], input: &str) -> Vec<u8> {
    edit(bytes, 0, input)
}

fn edit(bytes: &[u8], col: u32, input: &str) -> Vec<u8> {
    let app = grind_sheet::App::new();
    app.open_bytes("budget.fods", bytes).unwrap();
    app.enter(
        0,
        grind_sheet::Pos::new(0, col),
        input,
        grind_sheet::RecalcMode::Document,
    )
    .unwrap();
    app.save_bytes(grind_sheet::Form::Flat).unwrap()
}

#[test]
fn hello_says_what_it_offers() {
    let dir = Dir::new("hello");
    let server = Server::new(&dir.0, None, &[]).unwrap();
    // Its own files are none of the person's repository.
    let ignored = std::fs::read_to_string(dir.0.join(".grind/.gitignore")).unwrap();
    assert_eq!(ignored, "*\n");
    let hello = server.handle(&get("/api/v1/hello"));
    assert_eq!(hello.status, 200);
    let body = json(&hello);
    assert_eq!(body["protocol"], grind_server::PROTOCOL);
    assert_eq!(body["offers"], serde_json::json!(["store"]));
    assert_eq!(body["commit"], grind_core::build_info::COMMIT);
    assert!(body["source"].as_str().unwrap().starts_with("https://"));
}

#[test]
fn a_listed_document_says_its_size_and_when_it_was_written() {
    let dir = Dir::new("entry");
    let sheet = data("sheet/tests/data/kb/formula.fods");
    let path = dir.0.join("budget.fods");
    std::fs::write(&path, &sheet).unwrap();
    let written = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(written).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let listed = &docs(&server)[0];
    assert_eq!(listed["size"], sheet.len());
    assert_eq!(listed["modified"], 1_700_000_000);
    // The tag is FNV-1a (`doc/server.md` §4): the same file is the same version after an update.
    assert_eq!(grind_server::etag(b"foobar"), "\"85944171f73967e8\"");
    let id = listed["id"].as_str().unwrap();
    assert_eq!(id.len(), 12, "{id}");
    assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
}

#[test]
fn a_store_that_is_no_directory_is_refused() {
    let dir = Dir::new("no-directory");
    let refused = |path: &Path| Server::new(path, None, &[]).err().unwrap();
    assert!(refused(&dir.0.join("nowhere")).contains("nowhere"));
    let file = dir.0.join("a.fods");
    std::fs::write(&file, "").unwrap();
    assert!(refused(&file).ends_with("a.fods is not a directory"));
}

#[test]
fn every_answer_forbids_guessing_and_framing() {
    let dir = Dir::new("headers");
    let server = Server::new(&dir.0, None, &[]).unwrap();
    for (path, cached) in [("/api/v1/docs", "no-store"), ("/", "no-cache")] {
        let answer = server.handle(&get(path));
        assert_eq!(answer.header("Cache-Control"), Some(cached), "{path}");
        assert_eq!(answer.header("X-Content-Type-Options"), Some("nosniff"));
        assert_eq!(answer.header("X-Frame-Options"), Some("DENY"));
    }
}

#[test]
fn a_verb_or_a_field_that_is_missing_is_said() {
    let dir = Dir::new("verbs");
    let sheet = data("sheet/tests/data/kb/formula.fods");
    std::fs::write(dir.0.join("a.fods"), &sheet).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let id = id_of(&server, "a.fods");
    let one = format!("/api/v1/docs/{id}");
    let status = |request: &Request| server.handle(request).status;
    for path in [
        "/api/v1/hello",
        "/api/v1/docs",
        &one,
        &format!("{one}/history"),
        &format!("{one}/restore"),
    ] {
        assert_eq!(status(&send("OPTIONS", path)), 405, "{path}");
    }
    assert_eq!(status(&get("/api/v1/nothing")), 404);
    assert_eq!(status(&send("POST", "/api/v1/docs").with_body(sheet)), 400);
    assert_eq!(status(&send("PATCH", &one).with_body("{}")), 400);
    let restore = format!("{one}/restore");
    assert_eq!(status(&send("POST", &restore)), 428);
    let any = || send("POST", &restore).with_header("If-Match", "*");
    assert_eq!(status(&any()), 400);
    // No repository, so nothing to go back to.
    let rev = "0123456789abcdef0123456789abcdef01234567";
    let known = any().with_body(format!(r#"{{"rev":"{rev}"}}"#));
    assert_eq!(status(&known), 404);
    assert_eq!(status(&get(&format!("{one}/history"))), 404);
}

#[test]
fn renaming_minds_the_version_the_directory_and_its_neighbours() {
    let dir = Dir::new("rename-more");
    let sheet = data("sheet/tests/data/kb/formula.fods");
    std::fs::create_dir(dir.0.join("home")).unwrap();
    std::fs::write(dir.0.join("home/a.fods"), &sheet).unwrap();
    std::fs::write(dir.0.join("home/taken.fods"), &sheet).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let id = id_of(&server, "home/a.fods");
    let neighbour = id_of(&server, "home/taken.fods");
    let to = |name: &str, tag: &str| {
        let request = send("PATCH", &format!("/api/v1/docs/{id}"))
            .with_header("If-Match", tag)
            .with_body(format!(r#"{{"name":"{name}"}}"#));
        server.handle(&request)
    };
    let tag = grind_server::etag(&sheet);
    assert_eq!(to("home/b.fods", "\"0\"").status, 412);
    assert_eq!(to("home/taken.fods", &tag).status, 409);
    // Its own name is no change, and a weak tag names the same version.
    assert_eq!(to("home/a.fods", &format!("W/{tag}")).status, 200);
    let moved = to("home/b.fods", &tag);
    assert_eq!(moved.status, 200);
    assert_eq!(json(&moved)["name"], "home/b.fods");
    assert_eq!(moved.header("ETag"), Some(tag.as_str()));
    let names: Vec<_> = docs(&server).iter().map(|d| d["name"].clone()).collect();
    assert_eq!(names, ["home/b.fods", "home/taken.fods"]);
    assert_eq!(id_of(&server, "home/b.fods"), id);
    assert_eq!(id_of(&server, "home/taken.fods"), neighbour);

    // To the top, and into folders that were not there: still the same document.
    assert_eq!(json(&to("b.fods", &tag))["name"], "b.fods");
    assert_eq!(to("2026/trip/b.fods", &tag).status, 200);
    assert_eq!(id_of(&server, "2026/trip/b.fods"), id);
    assert_eq!(
        std::fs::read(dir.0.join("2026/trip/b.fods")).unwrap(),
        sheet
    );
    assert!(!dir.0.join("home/b.fods").exists());
}

#[test]
fn a_new_document_goes_into_the_folder_its_name_says() {
    let dir = Dir::new("folders");
    let sheet = data("sheet/tests/data/kb/formula.fods");
    std::fs::write(dir.0.join("file"), "not a folder").unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let create = |name: &str| {
        let request = send("POST", &format!("/api/v1/docs?name={name}")).with_body(sheet.clone());
        server.handle(&request).status
    };
    assert_eq!(create("2026/trip/plan.fods"), 201);
    assert_eq!(create("2026/plan.fods"), 201);
    assert_eq!(create("2026/plan.fods"), 409);
    let names: Vec<_> = docs(&server).iter().map(|d| d["name"].clone()).collect();
    assert_eq!(names, ["2026/plan.fods", "2026/trip/plan.fods"]);
    for refused in [
        "../out.fods",
        "a/../../out.fods",
        "/out.fods",
        "a//b.fods",
        "a/.b.fods",
        ".grind/b.fods",
        "a%5Cb.fods",
        "a/",
        "file/b.fods",
    ] {
        assert_eq!(create(refused), 400, "{refused}");
    }
    assert!(!dir.0.join("a").exists(), "a refused name makes no folder");
}

#[cfg(unix)]
#[test]
fn a_linked_folder_takes_no_document_out_of_the_store() {
    let dir = Dir::new("linked-folder");
    let elsewhere = Dir::new("linked-elsewhere");
    let sheet = data("sheet/tests/data/kb/formula.fods");
    std::fs::write(dir.0.join("a.fods"), &sheet).unwrap();
    std::os::unix::fs::symlink(&elsewhere.0, dir.0.join("out")).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let id = id_of(&server, "a.fods");
    let create = send("POST", "/api/v1/docs?name=out/b.fods").with_body(sheet);
    assert_eq!(server.handle(&create).status, 400);
    let deeper =
        send("PATCH", &format!("/api/v1/docs/{id}")).with_body(r#"{"name":"out/x/b.fods"}"#);
    assert_eq!(server.handle(&deeper).status, 400);
    assert_eq!(std::fs::read_dir(&elsewhere.0).unwrap().count(), 0);
    assert!(dir.0.join("a.fods").exists());
}

#[test]
fn a_document_gone_from_the_directory_is_gone_from_the_library() {
    let dir = Dir::new("gone");
    let sheet = data("sheet/tests/data/kb/formula.fods");
    std::fs::write(dir.0.join("a.fods"), &sheet).unwrap();
    std::fs::write(dir.0.join("b.fods"), &sheet).unwrap();
    std::fs::write(dir.0.join("notes.txt"), "not a document").unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let index = || std::fs::read_to_string(dir.0.join(".grind/index.json")).unwrap();
    let id = id_of(&server, "a.fods");
    assert!(index().contains("a.fods"));
    assert!(!index().contains("notes.txt"));
    std::fs::remove_file(dir.0.join("a.fods")).unwrap();
    assert_eq!(docs(&server).len(), 1);
    assert!(!index().contains("a.fods"), "{}", index());
    // The same name later is another document.
    std::fs::write(dir.0.join("a.fods"), &sheet).unwrap();
    assert_ne!(id_of(&server, "a.fods"), id);
}

#[test]
fn a_page_file_has_the_type_of_its_extension() {
    let dir = Dir::new("types-store");
    let page = Dir::new("types");
    let server = Server::new(&dir.0, Some(page.0.clone()), &[]).unwrap();
    for (name, wanted) in [
        ("a.html", "text/html; charset=utf-8"),
        ("a.css", "text/css; charset=utf-8"),
        ("a.js", "text/javascript; charset=utf-8"),
        ("a.wasm", "application/wasm"),
        ("a.json", "application/json"),
        ("a.ttf", "font/ttf"),
        ("a.svg", "image/svg+xml"),
        ("a.png", "image/png"),
        ("de.aff", "text/plain; charset=utf-8"),
        ("de.dic", "text/plain; charset=utf-8"),
        ("a.txt", "text/plain; charset=utf-8"),
        ("a.fods", "application/vnd.oasis.opendocument.spreadsheet"),
        ("a.fodt", "application/vnd.oasis.opendocument.text"),
        ("a.bin", "application/octet-stream"),
        ("LICENSE", "application/octet-stream"),
    ] {
        std::fs::write(page.0.join(name), "x").unwrap();
        let answer = server.handle(&get(&format!("/{name}")));
        assert_eq!(answer.header("Content-Type"), Some(wanted), "{name}");
    }
}

#[test]
fn the_library_is_the_directory() {
    let dir = Dir::new("library");
    std::fs::write(
        dir.0.join("budget.fods"),
        data("sheet/tests/data/kb/formula.fods"),
    )
    .unwrap();
    std::fs::create_dir(dir.0.join("letters")).unwrap();
    std::fs::write(
        dir.0.join("letters/one.fodt"),
        data("text/tests/data/numbered-list.fodt"),
    )
    .unwrap();
    std::fs::write(dir.0.join("notes.txt"), "not a document").unwrap();
    std::fs::write(dir.0.join(".hidden.fods"), "hidden").unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let names: Vec<_> = docs(&server).iter().map(|d| d["name"].clone()).collect();
    assert_eq!(names, ["budget.fods", "letters/one.fodt"]);
    let kinds: Vec<_> = docs(&server).iter().map(|d| d["kind"].clone()).collect();
    assert_eq!(kinds, ["spreadsheet", "text"]);

    // Ids are kept: listing again, or after a restart, names the same documents the same way.
    let id = id_of(&server, "budget.fods");
    let again = Server::new(&dir.0, None, &[]).unwrap();
    assert_eq!(id_of(&again, "budget.fods"), id);

    let opened = server.handle(&get(&format!("/api/v1/docs/{id}")));
    assert_eq!(opened.status, 200);
    assert_eq!(opened.body, data("sheet/tests/data/kb/formula.fods"));
    let typed = |id: &str| {
        let answer = server.handle(&get(&format!("/api/v1/docs/{id}")));
        answer.header("Content-Type").unwrap().to_owned()
    };
    let odf = "application/vnd.oasis.opendocument";
    assert_eq!(typed(&id), format!("{odf}.spreadsheet"));
    let letter = id_of(&server, "letters/one.fodt");
    assert_eq!(typed(&letter), format!("{odf}.text"));
    assert_eq!(
        opened.header("ETag"),
        Some(grind_server::etag(&opened.body).as_str())
    );
    assert_eq!(server.handle(&get("/api/v1/docs/nope")).status, 404);
    let head = Request::new("HEAD", &format!("/api/v1/docs/{id}")).with_header("Host", "localhost");
    assert_eq!(server.handle(&head).header("ETag"), opened.header("ETag"));
}

#[test]
fn a_save_from_the_page_is_the_file_the_cli_would_write() {
    let dir = Dir::new("save");
    let original = data("sheet/tests/data/kb/formula.fods");
    std::fs::write(dir.0.join("budget.fods"), &original).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let id = id_of(&server, "budget.fods");
    let opened = server.handle(&get(&format!("/api/v1/docs/{id}")));
    let tag = opened.header("ETag").unwrap().to_owned();

    let edited = edit_a1(&opened.body, "7");
    let put = send("PUT", &format!("/api/v1/docs/{id}"))
        .with_header("If-Match", &tag)
        .with_body(edited.clone());
    let saved = server.handle(&put);
    assert_eq!(
        saved.status,
        200,
        "{}",
        String::from_utf8_lossy(&saved.body)
    );
    let on_disk = std::fs::read(dir.0.join("budget.fods")).unwrap();
    // `grind sheet set budget.fods A1 7` is the same core over the same file.
    assert_eq!(on_disk, edit_a1(&original, "7"));
    assert_eq!(on_disk, edited);
    assert_ne!(saved.header("ETag"), Some(tag.as_str()));
}

#[test]
fn the_second_save_from_an_old_version_is_refused() {
    let dir = Dir::new("conflict");
    std::fs::write(
        dir.0.join("budget.fods"),
        data("sheet/tests/data/kb/formula.fods"),
    )
    .unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let id = id_of(&server, "budget.fods");
    let opened = server.handle(&get(&format!("/api/v1/docs/{id}")));
    let tag = opened.header("ETag").unwrap().to_owned();
    let path = format!("/api/v1/docs/{id}");

    let first = send("PUT", &path)
        .with_header("If-Match", &tag)
        .with_body(edit_a1(&opened.body, "1"));
    assert_eq!(server.handle(&first).status, 200);
    let second = send("PUT", &path)
        .with_header("If-Match", &tag)
        .with_body(edit_a1(&opened.body, "2"));
    let refused = server.handle(&second);
    assert_eq!(refused.status, 412);
    let now = grind_server::etag(&std::fs::read(dir.0.join("budget.fods")).unwrap());
    assert_eq!(refused.header("ETag"), Some(now.as_str()));
    // Overwriting is a choice the page offers, and says so with `*`.
    let forced = send("PUT", &path)
        .with_header("If-Match", "*")
        .with_body(edit_a1(&opened.body, "2"));
    assert_eq!(server.handle(&forced).status, 200);
    // A save that names no version at all is not guessed at.
    let blind = send("PUT", &path).with_body(edit_a1(&opened.body, "3"));
    assert_eq!(server.handle(&blind).status, 428);

    // Another program writing the file is a new version too.
    let before = server
        .handle(&get(&path))
        .header("ETag")
        .unwrap()
        .to_owned();
    std::fs::write(dir.0.join("budget.fods"), edit_a1(&opened.body, "9")).unwrap();
    let stale = send("PUT", &path)
        .with_header("If-Match", &before)
        .with_body(edit_a1(&opened.body, "4"));
    assert_eq!(server.handle(&stale).status, 412);
}

#[test]
fn what_is_written_must_be_the_document_the_name_says() {
    let dir = Dir::new("check");
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let sheet = data("sheet/tests/data/kb/formula.fods");
    let text = data("text/tests/data/numbered-list.fodt");
    let create = |name: &str, bytes: &[u8]| {
        server.handle(&send("POST", &format!("/api/v1/docs?name={name}")).with_body(bytes.to_vec()))
    };
    assert_eq!(
        create("a.fods", &text).status,
        422,
        "a text document as a spreadsheet"
    );
    assert_eq!(
        create("a.ods", &sheet).status,
        422,
        "a flat file as a package"
    );
    assert_eq!(create("a.fods", b"<nonsense").status, 422);
    assert_eq!(create("../a.fods", &sheet).status, 400);
    assert_eq!(create(".a.fods", &sheet).status, 400);
    assert_eq!(create("a.txt", &sheet).status, 400);
    assert!(
        std::fs::read_dir(&dir.0).unwrap().all(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with('.'))
    );

    let made = create("Haushalt%202026.fods", &sheet);
    assert_eq!(made.status, 201);
    assert_eq!(json(&made)["name"], "Haushalt 2026.fods");
    assert_eq!(
        std::fs::read(dir.0.join("Haushalt 2026.fods")).unwrap(),
        sheet
    );
    assert_eq!(create("Haushalt%202026.fods", &sheet).status, 409);
    // The id answered is the new document's, whatever is there already.
    for name in ["b.fods", "c.fods", "d.fods"] {
        assert_eq!(json(&create(name, &sheet))["id"], id_of(&server, name));
    }
}

#[test]
fn rename_and_delete_keep_the_id_and_the_bytes() {
    let dir = Dir::new("rename");
    let sheet = data("sheet/tests/data/kb/formula.fods");
    std::fs::write(dir.0.join("old.fods"), &sheet).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let id = id_of(&server, "old.fods");
    let path = format!("/api/v1/docs/{id}");

    let renamed = server.handle(&send("PATCH", &path).with_body(r#"{"name":"new.fods"}"#));
    assert_eq!(renamed.status, 200);
    assert_eq!(id_of(&server, "new.fods"), id);
    assert_eq!(docs(&server).len(), 1);
    let kind_change = server.handle(&send("PATCH", &path).with_body(r#"{"name":"new.ods"}"#));
    assert_eq!(kind_change.status, 400);

    assert_eq!(server.handle(&send("DELETE", &path)).status, 204);
    assert!(docs(&server).is_empty(), "{:?}", docs(&server));
    let trash = dir.0.join(".grind/trash").join(format!("{id}-new.fods"));
    assert_eq!(std::fs::read(trash).unwrap(), sheet);
}

#[test]
fn a_request_from_elsewhere_is_refused() {
    let dir = Dir::new("foreign");
    std::fs::write(
        dir.0.join("a.fods"),
        data("sheet/tests/data/kb/formula.fods"),
    )
    .unwrap();
    let server = Server::new(&dir.0, None, &["grind.home.arpa".to_owned()]).unwrap();
    let id = id_of(&server, "a.fods");

    // DNS rebinding: a name this server is not.
    let rebound = Request::new("GET", "/api/v1/docs").with_header("Host", "evil.example:8080");
    assert_eq!(server.handle(&rebound).status, 421);
    let no_port = Request::new("GET", "/api/v1/docs").with_header("Host", "localhost:evil");
    assert_eq!(server.handle(&no_port).status, 421);
    let unnamed = Request::new("GET", "/api/v1/docs");
    assert_eq!(server.handle(&unnamed).status, 421);
    let proxied = Request::new("GET", "/api/v1/docs").with_header("Host", "grind.home.arpa");
    assert_eq!(server.handle(&proxied).status, 200);

    // A form on another site can post here; it cannot add the page's header, and its origin
    // gives it away when it tries.
    let forged =
        Request::new("DELETE", &format!("/api/v1/docs/{id}")).with_header("Host", "localhost:8080");
    assert_eq!(server.handle(&forged).status, 403);
    let cross =
        send("DELETE", &format!("/api/v1/docs/{id}")).with_header("Origin", "https://evil.example");
    assert_eq!(server.handle(&cross).status, 403);
    assert_eq!(docs(&server).len(), 1);
    let same = send("DELETE", &format!("/api/v1/docs/{id}"))
        .with_header("Origin", "http://127.0.0.1:8080");
    assert_eq!(server.handle(&same).status, 204);
}

#[test]
fn a_documents_link_is_the_page_with_it_open() {
    let dir = Dir::new("links");
    std::fs::write(
        dir.0.join("budget.fods"),
        data("sheet/tests/data/kb/minimal-with-styles.fods"),
    )
    .unwrap();
    let server = Server::new(&dir.0, Some(dir.0.clone()), &[]).unwrap();
    let id = id_of(&server, "budget.fods");
    let link = server.handle(&get(&format!("/d/{id}")));
    assert_eq!(link.status, 302);
    assert_eq!(
        link.header("Location"),
        Some(format!("../?open={id}").as_str())
    );
    // Only an id is ever put into the answer.
    for path in [
        "/d/",
        "/d/budget.fods",
        "/d/0123456789ab/x",
        "/d/0123456789a%0a",
    ] {
        assert_eq!(server.handle(&get(path)).status, 404, "{path}");
    }
}

#[test]
fn the_page_is_served_and_nothing_beside_it() {
    let dir = Dir::new("page-store");
    let page = Dir::new("page");
    std::fs::write(page.0.join("index.html"), "<title>grind</title>").unwrap();
    std::fs::write(page.0.join("grind_web_bg.wasm"), b"\0asm").unwrap();
    std::fs::write(page.0.join(".secret"), "no").unwrap();
    std::fs::write(dir.0.join("outside.txt"), "no").unwrap();
    let server = Server::new(&dir.0, Some(page.0.clone()), &[]).unwrap();

    let index = server.handle(&get("/"));
    assert_eq!(
        (index.status, index.body.as_slice()),
        (200, &b"<title>grind</title>"[..])
    );
    let wasm = server.handle(&get("/grind_web_bg.wasm"));
    assert_eq!(wasm.header("Content-Type"), Some("application/wasm"));
    for path in [
        "/.secret",
        "/../outside.txt",
        "/%2e%2e/outside.txt",
        "/nope.js",
    ] {
        assert_eq!(server.handle(&get(path)).status, 404, "{path}");
    }
    assert_eq!(server.handle(&send("PUT", "/index.html")).status, 405);

    // A `.gz` beside a file is that file, for a browser that takes gzip.
    std::fs::write(page.0.join("grind_web_bg.wasm.gz"), b"\x1f\x8b").unwrap();
    let compressed =
        server.handle(&get("/grind_web_bg.wasm").with_header("Accept-Encoding", "gzip, br"));
    assert_eq!(compressed.body, b"\x1f\x8b");
    assert_eq!(compressed.header("Content-Encoding"), Some("gzip"));
    assert_eq!(compressed.header("Content-Type"), Some("application/wasm"));
    assert_eq!(compressed.header("Vary"), Some("Accept-Encoding"));
    for refused in ["", "br", "gzip;q=0", "identity"] {
        let plain =
            server.handle(&get("/grind_web_bg.wasm").with_header("Accept-Encoding", refused));
        assert_eq!(plain.body, b"\0asm", "{refused:?}");
        assert_eq!(plain.header("Content-Encoding"), None, "{refused:?}");
    }

    let bare = Server::new(&dir.0, None, &[]).unwrap();
    assert_eq!(bare.handle(&get("/")).status, 404);
    assert_eq!(bare.handle(&get("/api/v1/hello")).status, 200);
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn in_a_git_work_tree_every_save_is_a_commit() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("no git: skipped");
        return;
    }
    let dir = Dir::new("history");
    git(&dir.0, &["init", "-q"]);
    git(&dir.0, &["config", "user.name", "Test"]);
    git(&dir.0, &["config", "user.email", "test@example.invalid"]);
    git(&dir.0, &["config", "commit.gpgsign", "false"]);
    let server = Server::new(&dir.0, None, &[]).unwrap();
    assert_eq!(
        json(&server.handle(&get("/api/v1/hello")))["offers"],
        serde_json::json!(["store", "history"])
    );
    // No formulas, so B1, one line in the file, is all that changes.
    let sheet = data("sheet/tests/data/kb/minimal-with-styles.fods");
    let made =
        server.handle(&send("POST", "/api/v1/docs?name=budget.fods").with_body(sheet.clone()));
    assert_eq!(made.status, 201);
    let id = json(&made)["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/docs/{id}");

    let mut bytes = sheet.clone();
    for n in 1..=20 {
        let tag = grind_server::etag(&bytes);
        bytes = edit(&bytes, 1, &n.to_string());
        let put = send("PUT", &path)
            .with_header("If-Match", &tag)
            .with_body(bytes.clone());
        assert_eq!(server.handle(&put).status, 200);
        // One cell is one line of diff, both ways.
        let stat = git(&dir.0, &["show", "--numstat", "--format=", "HEAD"]);
        assert_eq!(stat.trim(), "1\t1\tbudget.fods", "save {n}");
    }
    let renamed = server.handle(&send("PATCH", &path).with_body(r#"{"name":"plan.fods"}"#));
    assert_eq!(renamed.status, 200);

    let history = json(&server.handle(&get(&format!("{path}/history"))));
    let versions = history["versions"].as_array().unwrap();
    // Added, twenty saves, renamed — and the rename followed.
    assert_eq!(versions.len(), 22);
    assert_eq!(versions[0]["subject"], "Rename budget.fods to plan.fods");
    assert_eq!(versions[21]["subject"], "Add budget.fods");
    assert_eq!(versions[1]["author"], "Test");

    let first = versions[21]["rev"].as_str().unwrap();
    let at = server.handle(&get(&format!("{path}/at/{first}")));
    assert_eq!(at.body, sheet);
    assert_eq!(server.handle(&get(&format!("{path}/at/HEAD"))).status, 404);

    let restore = send("POST", &format!("{path}/restore"))
        .with_header("If-Match", &grind_server::etag(&bytes))
        .with_body(format!(r#"{{"rev":"{first}"}}"#));
    let restored = server.handle(&restore);
    assert_eq!(
        restored.status,
        200,
        "{}",
        String::from_utf8_lossy(&restored.body)
    );
    assert_eq!(std::fs::read(dir.0.join("plan.fods")).unwrap(), sheet);
    assert!(git(&dir.0, &["log", "-1", "--format=%s"]).starts_with("Restore plan.fods to "));
    // The store's own directory is never part of the history.
    assert!(!git(&dir.0, &["ls-files"]).contains(".grind"));

    assert_eq!(server.handle(&send("DELETE", &path)).status, 204);
    assert_eq!(
        git(&dir.0, &["log", "-1", "--format=%s"]).trim(),
        "Delete plan.fods"
    );
}

/// A hook may take as long as it likes: everybody else reads on, and the saves keep their order.
#[cfg(unix)]
#[test]
fn nobody_waits_for_somebody_elses_commit() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    let Some((dir, server)) = behind_a_login("slow-hook") else {
        return;
    };
    let sheet = data("sheet/tests/data/kb/minimal-with-styles.fods");
    let anna = |method: &str, path: &str| send(method, path).with_header("Remote-User", "anna");
    let make = |name: &str| {
        let made = anna("POST", &format!("/api/v1/docs?name={name}")).with_body(sheet.clone());
        let made = json(&server.handle(&made));
        format!("/api/v1/docs/{}", made["id"].as_str().unwrap())
    };
    let (one, other) = (make("one.fods"), make("other.fods"));

    let (running, go) = (dir.0.join(".grind/running"), dir.0.join(".grind/go"));
    let hook = dir.0.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    let script = "#!/bin/sh\ntouch .grind/running\nwhile [ ! -e .grind/go ]; do sleep 0.02; done\n";
    std::fs::write(&hook, script).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let wait_for = |what: &str, done: &dyn Fn() -> bool| {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    let save = |path: &str, input: &str| {
        let put = anna("PUT", path).with_header("If-Match", &grind_server::etag(&sheet));
        server.handle(&put.with_body(edit_a1(&sheet, input)))
    };
    std::thread::scope(|scope| {
        let first = scope.spawn(|| save(&one, "1"));
        wait_for("the hook runs", &|| running.exists());
        let second = scope.spawn(|| save(&other, "2"));
        // The commit is under way until `go`, so an answer to any of these did not wait for it.
        let (answers, answered) = std::sync::mpsc::channel();
        scope.spawn(|| {
            let answers = answers;
            for path in [
                "/api/v1/hello",
                "/api/v1/docs",
                one.as_str(),
                other.as_str(),
            ] {
                answers.send(server.handle(&get(path))).unwrap();
            }
        });
        let answered: Vec<_> = (0..4)
            .map(|_| answered.recv_timeout(Duration::from_secs(20)))
            .collect();
        let saving = !first.is_finished() && !second.is_finished();
        std::fs::write(&go, "").unwrap();
        let answered: Vec<Response> = answered.into_iter().map(Result::unwrap).collect();
        assert!(saving, "a save waits for its own commit");
        assert!(answered.iter().all(|answer| answer.status == 200));
        assert_eq!(answered[2].body, edit_a1(&sheet, "1"), "written, and read");
        assert_eq!(first.join().unwrap().status, 200);
        assert_eq!(second.join().unwrap().status, 200);
    });
    let log = git(&dir.0, &["log", "-2", "--format=%s"]);
    assert_eq!(log, "Save other.fods\nSave one.fods\n");
}

#[test]
fn a_kept_history_starts_with_the_documents_as_they_were_found() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("no git: skipped");
        return;
    }
    let dir = Dir::new("keep-history");
    let sheet = data("sheet/tests/data/kb/minimal-with-styles.fods");
    std::fs::write(dir.0.join("budget.fods"), &sheet).unwrap();
    // Another document altogether, or git follows the one into the other.
    let letter = data("examples/letters/brief-din5008.fodt");
    std::fs::write(dir.0.join("old.fodt"), &letter).unwrap();
    std::fs::write(dir.0.join("gone.fodt"), &letter).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    server.keep_history().unwrap();
    git(&dir.0, &["config", "commit.gpgsign", "false"]);
    assert_eq!(
        json(&server.handle(&get("/api/v1/hello")))["offers"],
        serde_json::json!(["store", "history"])
    );
    let path = |name: &str| format!("/api/v1/docs/{}", id_of(&server, name));
    let subjects = |path: &str| -> Vec<String> {
        json(&server.handle(&get(&format!("{path}/history"))))["versions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["subject"].as_str().unwrap().to_owned())
            .collect()
    };

    let budget = path("budget.fods");
    assert_eq!(subjects(&budget), Vec::<String>::new(), "nothing saved yet");
    let put = send("PUT", &budget)
        .with_header("If-Match", &grind_server::etag(&sheet))
        .with_body(edit(&sheet, 1, "7"));
    assert_eq!(server.handle(&put).status, 200);
    assert_eq!(
        subjects(&budget),
        ["Save budget.fods", "budget.fods as it was found"]
    );

    let old = path("old.fodt");
    let renamed = server.handle(&send("PATCH", &old).with_body(r#"{"name":"new.fodt"}"#));
    assert_eq!(renamed.status, 200);
    assert_eq!(
        subjects(&old),
        ["Rename old.fodt to new.fodt", "old.fodt as it was found"]
    );
    assert_eq!(
        server.handle(&send("DELETE", &path("gone.fodt"))).status,
        204
    );
    assert_eq!(
        git(&dir.0, &["log", "-1", "--format=%s"]).trim(),
        "Delete gone.fodt"
    );

    // A repository that is there already is used, not made again.
    server.keep_history().unwrap();
    Server::new(&dir.0, None, &[])
        .unwrap()
        .keep_history()
        .unwrap();
    assert_eq!(git(&dir.0, &["rev-list", "--count", "HEAD"]).trim(), "6");
}

#[cfg(unix)]
#[test]
fn a_save_keeps_the_files_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new("mode");
    let path = dir.0.join("private.fods");
    let original = data("sheet/tests/data/kb/minimal-with-styles.fods");
    std::fs::write(&path, &original).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let id = id_of(&server, "private.fods");
    let put = send("PUT", &format!("/api/v1/docs/{id}"))
        .with_header("If-Match", "*")
        .with_body(edit_a1(&original, "7"));
    assert_eq!(server.handle(&put).status, 200);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "a private document became readable to others");
}

#[cfg(unix)]
#[test]
fn a_document_swapped_for_a_link_is_not_written_through_it() {
    let dir = Dir::new("swap");
    let outside = Dir::new("swap-outside");
    let original = data("sheet/tests/data/kb/minimal-with-styles.fods");
    std::fs::write(dir.0.join("budget.fods"), &original).unwrap();
    std::fs::write(outside.0.join("other.fods"), &original).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let id = id_of(&server, "budget.fods");

    // The index knows the name; the file under it is now a link out of the store.
    std::fs::remove_file(dir.0.join("budget.fods")).unwrap();
    std::os::unix::fs::symlink(outside.0.join("other.fods"), dir.0.join("budget.fods")).unwrap();
    let put = send("PUT", &format!("/api/v1/docs/{id}"))
        .with_header("If-Match", "*")
        .with_body(edit_a1(&original, "7"));
    assert_eq!(server.handle(&put).status, 404);
    assert_eq!(
        server.handle(&get(&format!("/api/v1/docs/{id}"))).status,
        404
    );
    assert_eq!(
        std::fs::read(outside.0.join("other.fods")).unwrap(),
        original,
        "the save went out of the store"
    );
}

#[test]
fn a_name_that_is_a_pathspec_commits_only_itself() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("no git: skipped");
        return;
    }
    let dir = Dir::new("pathspec");
    git(&dir.0, &["init", "-q"]);
    git(&dir.0, &["config", "user.name", "Test"]);
    git(&dir.0, &["config", "user.email", "test@example.invalid"]);
    git(&dir.0, &["config", "commit.gpgsign", "false"]);
    let sheet = data("sheet/tests/data/kb/minimal-with-styles.fods");
    std::fs::write(dir.0.join("untracked.fods"), &sheet).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();

    let made = server.handle(&send("POST", "/api/v1/docs?name=%3A(glob)*.fods").with_body(sheet));
    assert_eq!(made.status, 201);
    let committed = git(&dir.0, &["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(committed.trim(), ":(glob)*.fods");
}

/// A store with a history whose own identity is `Test`, behind a proxy that sets `Remote-User`.
fn behind_a_login(name: &str) -> Option<(Dir, Server)> {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("no git: skipped");
        return None;
    }
    let dir = Dir::new(name);
    git(&dir.0, &["init", "-q"]);
    git(&dir.0, &["config", "user.name", "Test"]);
    git(&dir.0, &["config", "user.email", "test@example.invalid"]);
    git(&dir.0, &["config", "commit.gpgsign", "false"]);
    let mut server = Server::new(&dir.0, None, &[]).unwrap();
    server.trust_user_header("Remote-User").unwrap();
    Some((dir, server))
}

#[test]
fn every_write_is_committed_as_the_user_the_proxy_names() {
    let Some((dir, server)) = behind_a_login("user") else {
        return;
    };
    let last = || {
        let line = git(&dir.0, &["log", "-1", "--format=%s|%an|%ae|%cn|%ce"]);
        line.trim().to_owned()
    };
    let sheet = data("sheet/tests/data/kb/minimal-with-styles.fods");
    // Another program's file: what a save replaces is nobody's here.
    std::fs::write(dir.0.join("a.fods"), &sheet).unwrap();
    let path = format!("/api/v1/docs/{}", id_of(&server, "a.fods"));
    let act = |request: Request, user: &str| {
        let answer = server.handle(&request.with_header("remote-user", user));
        assert!(answer.status < 300, "{}", json(&answer));
    };
    let put = send("PUT", &path).with_header("If-Match", "*");
    act(put.with_body(edit(&sheet, 1, "7")), "anna");
    assert_eq!(
        last(),
        "Save a.fods|anna|anna@grind-serve.invalid|Test|test@example.invalid"
    );
    assert_eq!(
        git(&dir.0, &["log", "-1", "--skip=1", "--format=%s|%an"]).trim(),
        "a.fods as it was found|Test"
    );
    let first = git(&dir.0, &["rev-parse", "HEAD~1"]);
    let restore = send("POST", &format!("{path}/restore"))
        .with_header("If-Match", "*")
        .with_body(format!(r#"{{"rev":"{}"}}"#, first.trim()));
    act(restore, "ben@example.org");
    assert!(
        last().ends_with("|ben@example.org|ben@example.org|Test|test@example.invalid"),
        "{}",
        last()
    );
    let history = json(&server.handle(&get(&format!("{path}/history"))));
    assert_eq!(history["versions"][0]["author"], "ben@example.org");
    let rename = send("PATCH", &path).with_body(r#"{"name":"b.fods"}"#);
    act(rename, " Anna Müller ");
    assert!(
        last().starts_with(
            "Rename a.fods to b.fods|Anna Müller|Anna Müller@grind-serve.invalid|Test|"
        ),
        "{}",
        last()
    );
    act(send("DELETE", &path), "--amend");
    assert!(
        last().starts_with("Delete b.fods|--amend|--amend@"),
        "{}",
        last()
    );
    let create = send("POST", "/api/v1/docs?name=c.fods").with_body(sheet);
    act(create, "$(touch pwned); 'x' \"y\" @ home");
    assert!(
        last().starts_with("Add c.fods|$(touch pwned); 'x' \"y\" @ home|"),
        "{}",
        last()
    );
    assert!(!dir.0.join("pwned").exists());
    assert_eq!(git(&dir.0, &["rev-list", "--count", "HEAD"]).trim(), "6");
}

#[test]
fn a_write_that_names_nobody_is_refused_and_changes_nothing() {
    let Some((dir, server)) = behind_a_login("nobody") else {
        return;
    };
    let sheet = data("sheet/tests/data/kb/minimal-with-styles.fods");
    std::fs::write(dir.0.join("a.fods"), &sheet).unwrap();
    let path = format!("/api/v1/docs/{}", id_of(&server, "a.fods"));
    let writes = || {
        [
            send("POST", "/api/v1/docs?name=b.fods").with_body(sheet.clone()),
            send("PUT", &path)
                .with_header("If-Match", "*")
                .with_body(edit(&sheet, 1, "7")),
            send("PATCH", &path).with_body(r#"{"name":"b.fods"}"#),
            send("POST", &format!("{path}/restore"))
                .with_header("If-Match", "*")
                .with_body(r#"{"rev":"0"}"#),
            send("DELETE", &path),
        ]
    };
    for write in writes() {
        let said = json(&server.handle(&write));
        assert!(
            said["error"].as_str().unwrap().contains("Remote-User"),
            "{said}"
        );
    }
    let long = "a".repeat(201);
    let bad = [
        "",
        "   ",
        "\t",
        "...",
        "\"\"",
        "anna\n",
        "an\nna",
        "anna\rben",
        "an\0na",
        "an\u{1f}na",
        "an\u{85}na",
        "anna <ben@example.org>",
        "a>b",
        &long,
    ];
    for value in bad {
        for write in writes() {
            let answer = server.handle(&write.with_header("Remote-User", value));
            assert_eq!(answer.status, 403, "{value:?}");
        }
        let hello = server.handle(&get("/api/v1/hello").with_header("Remote-User", value));
        assert_eq!(hello.status, 200);
        assert_eq!(json(&hello).get("user"), Some(&Value::Null), "{value:?}");
    }
    // Twice, even the same name: one of the two may be the browser's.
    for write in writes() {
        let twice = write
            .with_header("Remote-User", "anna")
            .with_header("REMOTE-USER", "anna");
        assert_eq!(server.handle(&twice).status, 403);
    }
    // Another spelling of the name is another header.
    for write in writes() {
        let other = write.with_header("Remote_User", "anna");
        assert_eq!(server.handle(&other).status, 403);
    }
    assert_eq!(std::fs::read(dir.0.join("a.fods")).unwrap(), sheet);
    assert_eq!(docs(&server).len(), 1);
    assert_eq!(server.handle(&get(&path)).status, 200, "reading needs none");
    assert!(
        !dir.0
            .join(".git/refs/heads")
            .read_dir()
            .unwrap()
            .any(|_| true)
    );

    // The longest name there may be is one git takes.
    let create = send("POST", "/api/v1/docs?name=b.fods")
        .with_body(sheet.clone())
        .with_header("Remote-User", &long[1..]);
    assert_eq!(server.handle(&create).status, 201);
    assert_eq!(
        git(&dir.0, &["log", "-1", "--format=%an"]).trim(),
        &long[1..]
    );
}

#[test]
fn a_header_nobody_named_is_not_believed() {
    let Some((dir, _)) = behind_a_login("untrusted") else {
        return;
    };
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let hello = server.handle(&get("/api/v1/hello").with_header("Remote-User", "anna"));
    assert_eq!(json(&hello).get("user"), None);
    let sheet = data("sheet/tests/data/kb/minimal-with-styles.fods");
    let create = send("POST", "/api/v1/docs?name=a.fods")
        .with_body(sheet)
        .with_header("Remote-User", "anna");
    assert_eq!(server.handle(&create).status, 201);
    assert_eq!(
        git(&dir.0, &["log", "-1", "--format=%an <%ae>"]).trim(),
        "Test <test@example.invalid>"
    );
}

#[test]
fn hello_says_who_the_proxy_says_is_there() {
    let dir = Dir::new("hello-user");
    let mut server = Server::new(&dir.0, None, &[]).unwrap();
    server.trust_user_header("Remote-User").unwrap();
    let hello = server.handle(&get("/api/v1/hello").with_header("Remote-User", "anna"));
    assert_eq!(json(&hello)["user"], "anna");
}

/// A spreadsheet whose A1 reads an empty cell.
fn reads_an_empty_cell() -> Vec<u8> {
    let bytes = data("sheet/tests/data/kb/minimal-with-styles.fods");
    edit(&bytes, 0, "=[.Z99]*2")
}

#[test]
fn the_library_is_checked_and_each_finding_has_its_document_and_address() {
    let dir = Dir::new("lint");
    std::fs::create_dir(dir.0.join("trip")).unwrap();
    std::fs::write(dir.0.join("trip/budget.fods"), reads_an_empty_cell()).unwrap();
    std::fs::write(dir.0.join("broken.fods"), "<office:document").unwrap();
    let blank = grind_text::write_bytes(&grind_text::Document::default(), grind_text::Form::Flat);
    std::fs::write(dir.0.join("clean.fodt"), blank.unwrap()).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();

    let answer = server.handle(&get("/api/v1/lint"));
    assert_eq!(answer.status, 200);
    let checked = json(&answer);
    assert_eq!(checked["checked"], 2);
    let docs = checked["docs"].as_array().unwrap();
    let names: Vec<&Value> = docs.iter().map(|d| &d["name"]).collect();
    assert_eq!(
        names,
        ["broken.fods", "trip/budget.fods"],
        "a clean one is not listed"
    );
    assert!(docs[0]["error"].is_string(), "{checked}");
    assert_eq!(docs[1]["id"], id_of(&server, "trip/budget.fods"));
    let found = docs[1]["diagnostics"].as_array().unwrap();
    let empty = found
        .iter()
        .find(|d| d["rule"] == "empty-reference")
        .unwrap();
    assert_eq!(empty["at"], "Sheet1.A1");
    assert_eq!(empty["severity"], "warning");

    let posted = server.handle(&send("POST", "/api/v1/lint"));
    assert_eq!(posted.status, 405);
}

/// A text document of one paragraph.
fn letter(text: &str) -> Vec<u8> {
    let app = grind_text::App::new();
    app.insert_text(
        grind_text::Caret {
            block: 0,
            offset: 0,
        },
        text,
    )
    .unwrap();
    app.save_bytes(grind_text::Form::Flat).unwrap()
}

#[test]
fn a_search_says_which_document_and_where_in_it() {
    let dir = Dir::new("search");
    std::fs::create_dir(dir.0.join("trip")).unwrap();
    let sheet = data("sheet/tests/data/kb/minimal-with-styles.fods");
    std::fs::write(
        dir.0.join("trip/costs.fods"),
        edit_a1(&sheet, "Ferry to Ærø"),
    )
    .unwrap();
    std::fs::write(dir.0.join("letter.fodt"), letter("Book the ferry")).unwrap();
    std::fs::write(dir.0.join("broken.fods"), "<office:document").unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();

    let found = json(&server.handle(&get("/api/v1/search?q=FERRY")));
    assert_eq!(found["truncated"], false);
    assert_eq!(found["unread"][0]["name"], "broken.fods");
    assert_eq!(
        found["hits"],
        serde_json::json!([
            {"id": id_of(&server, "letter.fodt"), "name": "letter.fodt", "at": "p1+9",
             "text": "Book the ferry"},
            {"id": id_of(&server, "trip/costs.fods"), "name": "trip/costs.fods", "at": "Sheet1.A1",
             "text": "Ferry to Ærø"},
        ])
    );
    let other = json(&server.handle(&get("/api/v1/search?q=to+%C3%A6r%C3%B8")));
    assert_eq!(other["hits"].as_array().unwrap().len(), 1, "{other}");
    for nothing in ["/api/v1/search", "/api/v1/search?q=", "/api/v1/search?q=+"] {
        assert_eq!(server.handle(&get(nothing)).status, 400, "{nothing}");
    }

    // The same answer with no server, and no store made of the directory.
    std::fs::remove_dir_all(dir.0.join(".grind")).unwrap();
    let direct = grind_server::search(&dir.0, "ferry").unwrap();
    let names: Vec<&str> = direct.hits.iter().map(|hit| hit.name.as_str()).collect();
    assert_eq!(names, ["letter.fodt", "trip/costs.fods"]);
    assert!(!dir.0.join(".grind").exists());
    assert!(grind_server::search(&dir.0.join("nowhere"), "ferry").is_err());
}

#[test]
fn a_search_that_finds_too_much_stops_and_says_so() {
    let dir = Dir::new("search-much");
    std::fs::write(dir.0.join("so.fodt"), letter(&"so ".repeat(600))).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let found = json(&server.handle(&get("/api/v1/search?q=so")));
    assert_eq!(found["truncated"], true);
    assert_eq!(found["hits"].as_array().unwrap().len(), 500);
}

#[test]
fn a_document_a_page_has_open_is_noted_until_the_page_closes_it() {
    let dir = Dir::new("open");
    git(&dir.0, &["init", "-q"]);
    let file = dir.0.join("budget.fods");
    std::fs::write(&file, data("sheet/tests/data/kb/formula.fods")).unwrap();
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let id = id_of(&server, "budget.fods");
    let ask = |method: &str, what: &str| {
        let answer = server.handle(&send(method, &format!("/api/v1/docs/{what}")));
        answer.status
    };
    let held = || grind_server::open_in_a_page(&file).is_some();
    assert!(!held());
    assert_eq!(ask("PUT", &format!("{id}/open?page=a1")), 204);
    assert!(held());

    // The server writes the document all the same, and neither the list nor git sees the note.
    let tag = docs(&server)[0]["etag"].as_str().unwrap().to_owned();
    let bytes = edit_a1(&std::fs::read(&file).unwrap(), "4");
    let save = send("PUT", &format!("/api/v1/docs/{id}")).with_header("If-Match", &tag);
    assert_eq!(server.handle(&save.with_body(bytes)).status, 200);
    assert_eq!(docs(&server).len(), 1);
    let kept = git(&dir.0, &["log", "--name-only", "--format="]);
    assert!(!kept.contains(".grind"), "{kept}");
    assert_eq!(git(&dir.0, &["status", "--porcelain"]), "");

    assert_eq!(ask("DELETE", &format!("{id}/open?page=b2")), 204);
    assert!(held(), "another page closing it is not this one");
    // The note goes with the document's id, whatever it is called.
    let rename = send("PATCH", &format!("/api/v1/docs/{id}")).with_body(r#"{"name": "b.fods"}"#);
    assert_eq!(server.handle(&rename).status, 200);
    assert!(grind_server::open_in_a_page(&dir.0.join("b.fods")).is_some());
    assert_eq!(ask("DELETE", &format!("{id}/open?page=a1")), 204);
    assert_eq!(grind_server::open_in_a_page(&dir.0.join("b.fods")), None);

    assert_eq!(ask("PUT", &format!("{id}/open?page=a1")), 204);
    assert_eq!(ask("DELETE", &id), 204);
    let note = dir.0.join(".grind/open").join(&id);
    assert!(!note.exists(), "deleted with the document");

    for (what, status) in [
        (format!("{id}/open?page=a1"), 404),
        ("000000000000/open?page=a1".to_owned(), 404),
        ("..%2F..%2Fx/open?page=a1".to_owned(), 405),
        (format!("{id}/open"), 400),
        (format!("{id}/open?page=..%2Fx"), 400),
    ] {
        assert_eq!(ask("PUT", &what), status, "{what}");
    }
    let forged = Request::new("PUT", &format!("/api/v1/docs/{id}/open?page=a1"))
        .with_header("Host", "127.0.0.1:8080");
    assert_eq!(server.handle(&forged).status, 403);
}

/// What is waiting in a stream, each event with the fields it says, and nothing else.
fn heard(listening: &grind_server::Listening) -> Vec<Value> {
    let mut events = Vec::new();
    loop {
        let text = listening
            .next(std::time::Duration::ZERO)
            .expect("it goes on");
        if text.starts_with(':') {
            return events;
        }
        let data = text.strip_prefix("data: ").unwrap().trim_end();
        events.push(serde_json::from_str(data).unwrap());
    }
}

#[test]
fn a_page_that_listens_hears_every_write() {
    let Some((_dir, server)) = behind_a_login("events") else {
        return;
    };
    let bytes = data("sheet/tests/data/kb/minimal-with-styles.fods");
    let (head, all) = server.listen(&get("/api/v1/events")).ok().unwrap();
    assert_eq!(head.header("Content-Type"), Some("text/event-stream"));
    assert_eq!(head.header("Cache-Control"), Some("no-store"));
    let anna = |method: &str, path: &str| send(method, path).with_header("Remote-User", "anna");

    let made = json(&server.handle(&anna("POST", "/api/v1/docs?name=a.fods").with_body(&*bytes)));
    let (id, first) = (made["id"].as_str().unwrap(), made["etag"].as_str().unwrap());
    let doc = format!("/api/v1/docs/{id}");
    let (_, one) = (server.listen(&get(&format!("/api/v1/events?doc={id}"))))
        .ok()
        .unwrap();
    assert_eq!(
        heard(&one),
        [serde_json::json!({ "what": "now", "id": id, "name": "a.fods", "etag": first })]
    );

    let put = anna("PUT", &doc).with_header("If-Match", first);
    let saved = json(&server.handle(&put.clone().with_body(edit_a1(&bytes, "7"))));
    // Refused, so nothing happened.
    assert_eq!(
        server.handle(&put.with_body(edit_a1(&bytes, "8"))).status,
        412
    );
    let rename = anna("PATCH", &doc).with_body(r#"{"name": "b.fods"}"#);
    assert_eq!(server.handle(&rename).status, 200);
    let versions = json(&server.handle(&get(&format!("{doc}/history"))));
    let oldest = versions["versions"].as_array().unwrap().last().unwrap()["rev"].clone();
    let restore = anna("POST", &format!("{doc}/restore")).with_header("If-Match", "*");
    let restore = restore.with_body(serde_json::json!({ "rev": oldest }).to_string());
    assert_eq!(server.handle(&restore).status, 200);
    let other = server.handle(&anna("POST", "/api/v1/docs?name=c.fods").with_body(&*bytes));
    assert_eq!(other.status, 201);
    assert_eq!(server.handle(&anna("DELETE", &doc)).status, 204);

    let event = |what: &str, name: &str, etag: &Value| serde_json::json!({ "what": what, "id": id, "name": name, "etag": etag, "by": "anna" });
    let mine = [
        event("saved", "a.fods", &saved["etag"]),
        event("renamed", "b.fods", &saved["etag"]),
        event("restored", "b.fods", &made["etag"]),
        serde_json::json!({ "what": "deleted", "id": id, "by": "anna" }),
    ];
    assert_eq!(heard(&one), mine, "one document's, and not the other's");
    let whats: Vec<Value> = heard(&all).iter().map(|e| e["what"].clone()).collect();
    assert_eq!(
        whats,
        [
            "created", "saved", "renamed", "restored", "created", "deleted"
        ]
    );

    // The page that asks about one that is gone is told so.
    let (_, late) = (server.listen(&get(&format!("/api/v1/events?doc={id}"))))
        .ok()
        .unwrap();
    assert_eq!(
        heard(&late),
        [serde_json::json!({ "what": "deleted", "id": id })]
    );
    drop(server);
    assert_eq!(late.next(std::time::Duration::from_secs(60)), None);
}

#[test]
fn only_a_get_of_this_servers_listens() {
    let dir = Dir::new("events-refused");
    let server = Server::new(&dir.0, None, &[]).unwrap();
    let foreign = Request::new("GET", "/api/v1/events").with_header("Host", "evil.example");
    assert_eq!(server.listen(&foreign).err().unwrap().status, 421);
    let path = get("/api/v1/events?doc=../index");
    assert_eq!(server.listen(&path).err().unwrap().status, 400);
    let write = send("POST", "/api/v1/events");
    assert!(!Server::is_listening(&write));
    assert_eq!(server.handle(&write).status, 405);
}
