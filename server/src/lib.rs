// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind serve`: the browser shell and a directory of documents behind it, on the loopback
//! address and nowhere else (`doc/server.md`, `doc/local-only.md`). The page probes
//! `api/v1/hello` and is the static page it always was when nothing answers.

#![warn(unreachable_pub)]

mod events;
mod git;
pub mod http;
mod library;
mod lock;
mod store;
mod user;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use events::Events;
use http::{Request, Response, percent_decode};
use lock::Open;
use store::{Refusal, Store, is_id};
use user::User;

pub use events::Listening;
pub use library::search;
pub use lock::open_in_a_page;
pub use store::etag;

/// What the page and the server agree on; bumped by a change either side would misread.
pub const PROTOCOL: u32 = 2;

/// How many places the page is told of, which is more than anybody reads.
const MOST_HITS: usize = 500;

/// How many requests are answered at once, the pages that listen not counted.
const MOST_AT_ONCE: usize = 128;

/// The largest document a request may carry.
const LARGEST: u64 = 64 * 1024 * 1024;

pub struct Options {
    /// The store.
    pub dir: PathBuf,
    /// 0 is any free port.
    pub port: u16,
    /// The built browser shell (`ui_web/dist`); without one only the API answers.
    pub page: Option<PathBuf>,
    /// Names besides `localhost` and `127.0.0.1` a request may be addressed to — a reverse
    /// proxy's.
    pub hosts: Vec<String>,
    /// Every document saved has its names, times and printer taken out
    /// (`grind_core::odf::scrub`).
    pub anonymous: bool,
    /// Make `dir` a git repository when it is in none, so that every save is kept.
    pub history: bool,
    /// The request header a reverse proxy puts the user in, who is then every write's author.
    /// `None` trusts no header.
    pub user_header: Option<String>,
}

pub struct Server {
    store: Store,
    open: Mutex<Open>,
    events: Events,
    /// Where the page is, for whoever is told that it has a document open.
    address: String,
    page: Option<PathBuf>,
    hosts: Vec<String>,
    anonymous: bool,
    user_header: Option<String>,
}

impl Server {
    pub fn new(dir: &Path, page: Option<PathBuf>, hosts: &[String]) -> Result<Server, String> {
        let mut allowed = vec!["localhost".to_owned(), "127.0.0.1".to_owned()];
        allowed.extend(hosts.iter().map(|h| h.to_ascii_lowercase()));
        let store = Store::open(dir)?;
        Ok(Server {
            open: Mutex::new(Open::new(store.root())),
            store,
            events: Events::default(),
            address: "http://127.0.0.1/".to_owned(),
            page,
            hosts: allowed,
            anonymous: false,
            user_header: None,
        })
    }

    /// Take the user from the request header `header`, and refuse a write without one.
    pub fn trust_user_header(&mut self, header: &str) -> Result<(), String> {
        user::check_header(header)?;
        self.user_header = Some(header.to_owned());
        Ok(())
    }

    /// Keep every save as a git commit, in a repository made for it when `dir` is in none.
    pub fn keep_history(&self) -> Result<(), String> {
        self.store.keep_history()
    }

    fn open(&self) -> std::sync::MutexGuard<'_, Open> {
        self.open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What a save writes: the bytes sent, scrubbed when the server saves anonymously.
    fn kept<'a>(&self, body: &'a [u8]) -> Result<std::borrow::Cow<'a, [u8]>, Refusal> {
        if !self.anonymous {
            return Ok(body.into());
        }
        let moment = grind_core::Moment::fixed(|name| std::env::var_os(name));
        grind_core::odf::scrub(body, &moment)
            .map(Into::into)
            .map_err(|e| Refusal::Unreadable(e.to_string()))
    }

    pub fn handle(&self, request: &Request) -> Response {
        if let Some(refused) = self.refuse_foreign(request) {
            return refused;
        }
        let response = match request.path.strip_prefix("/api/v1/") {
            Some(rest) => self.api(request, rest).with("Cache-Control", "no-store"),
            None => self.page(request).with("Cache-Control", "no-cache"),
        };
        guarded(response)
    }

    /// Whether `request` is answered by [`Server::listen`], with an answer that does not end.
    #[must_use]
    pub fn is_listening(request: &Request) -> bool {
        request.method == "GET" && request.path == "/api/v1/events"
    }

    /// The head of the answer to `GET api/v1/events`, and what follows it as it happens. With
    /// `?doc=ID` that is about this document alone, and first how it is now, so that a page that
    /// was not listening for a while has missed nothing.
    pub fn listen(&self, request: &Request) -> Result<(Response, Listening), Response> {
        if let Some(refused) = self.refuse_foreign(request) {
            return Err(refused);
        }
        let head = guarded(Response::bytes(200, "text/event-stream", Vec::new()))
            .with("Cache-Control", "no-store")
            // What nginx takes for "do not collect this".
            .with("X-Accel-Buffering", "no");
        let Some(id) = request.param("doc") else {
            return Ok((head, self.events.listen(None, None)));
        };
        if !is_id(&id) {
            return Err(Response::error(400, "that is not the id of a document"));
        }
        // Held until it listens, so that no save falls between the two.
        let docs = self.store.docs();
        let first = match docs.get(&id) {
            Ok((entry, _)) => happened("now", &entry, None),
            Err(Refusal::NotFound) => serde_json::json!({ "what": "deleted", "id": id }),
            Err(refusal) => return Err(refused(refusal)),
        };
        Ok((head, self.events.listen(Some(id), Some(&first))))
    }

    /// Tells the pages that listen of a write. Called while the documents are held, so they hear it
    /// in the order it happened in.
    fn wrote(&self, what: &str, by: Option<&User>) -> impl FnOnce(&store::Entry) {
        move |entry| self.events.tell(&entry.id, &happened(what, entry, by))
    }

    /// The loopback address is still reachable from every page the person's browser opens. A name
    /// that is not this server's is DNS rebinding, and a write without the page's own header, or
    /// from another origin, is a forged one.
    fn refuse_foreign(&self, request: &Request) -> Option<Response> {
        let known = |authority: &str| {
            let host = match authority.rsplit_once(':') {
                Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
                _ => authority,
            };
            self.hosts.iter().any(|h| h.eq_ignore_ascii_case(host))
        };
        if !request.header("Host").is_some_and(known) {
            return Some(Response::error(
                421,
                "this server does not answer to that name",
            ));
        }
        if matches!(request.method.as_str(), "GET" | "HEAD") {
            return None;
        }
        let origin_ok = request.header("Origin").is_none_or(|origin| {
            origin
                .split_once("://")
                .is_some_and(|(_, authority)| known(authority))
        });
        if request.header("X-Grind-Request").is_some() && origin_ok {
            None
        } else {
            Some(Response::error(
                403,
                "not a request from this server's page",
            ))
        }
    }

    fn api(&self, request: &Request, rest: &str) -> Response {
        let user = (self.user_header.as_deref()).map(|header| User::of(request, header));
        if let Some(Err(why)) = &user
            && !matches!(request.method.as_str(), "GET" | "HEAD")
        {
            return Response::error(403, why);
        }
        let by = user.as_ref().and_then(|user| user.as_ref().ok());
        // A HEAD is a GET whose body the HTTP layer drops: what it is for is the `ETag`.
        let method = match request.method.as_str() {
            "HEAD" => "GET",
            method => method,
        };
        // These two read every document, so the documents are let go of first.
        if let ("GET", "lint" | "search") = (method, rest) {
            let query = request.param("q").filter(|q| !q.trim().is_empty());
            let documents = self.store.docs().documents();
            return match (documents, rest, query) {
                (Err(refusal), ..) => refused(refusal),
                (Ok(documents), "lint", _) => Response::json(200, &library::lint(documents)),
                (Ok(documents), _, Some(query)) => {
                    Response::json(200, &library::find(documents, &query, MOST_HITS))
                }
                (Ok(_), _, None) => Response::error(400, "a search needs ?q="),
            };
        }
        let store = &self.store;
        let segments: Vec<&str> = rest.split('/').collect();
        let if_match = request.header("If-Match");
        let result = match (method, segments.as_slice()) {
            ("GET", ["hello"]) => return hello(store, user.is_some().then_some(by)),
            ("GET", ["docs"]) => store.docs().list().map(|docs| docs_json(&docs)),
            ("POST", ["docs"]) => match request.param("name") {
                Some(name) => self.kept(&request.body).and_then(|body| {
                    store
                        .create(&name, &body, by, self.wrote("created", by))
                        .map(|entry| Response::json(201, &entry).with("ETag", &entry.etag))
                }),
                None => Err(Refusal::BadName("a new document needs ?name=".to_owned())),
            },
            ("GET", ["docs", id]) => store.docs().get(id).map(|(entry, bytes)| {
                let kind = match entry.kind {
                    "spreadsheet" => grind_core::DocumentKind::Spreadsheet,
                    _ => grind_core::DocumentKind::Text,
                };
                Response::bytes(200, kind.media_type(), bytes).with("ETag", &entry.etag)
            }),
            ("PUT", ["docs", id]) => match if_match {
                Some(tag) => self
                    .kept(&request.body)
                    .and_then(|body| store.put(id, tag, &body, by, self.wrote("saved", by)))
                    .map(saved),
                None => return Response::error(428, "a save says which version it replaces"),
            },
            ("PATCH", ["docs", id]) => match json_field(&request.body, "name") {
                Some(name) => store
                    .rename(id, if_match, &name, by, self.wrote("renamed", by))
                    .map(saved),
                None => Err(Refusal::BadName("a rename needs {\"name\": …}".to_owned())),
            },
            ("DELETE", ["docs", id]) => store
                .delete(id, if_match, by, || {
                    self.open().forget(id);
                    let mut gone = serde_json::json!({ "what": "deleted", "id": id });
                    if let Some(user) = by {
                        gone["by"] = user.name().into();
                    }
                    self.events.tell(id, &gone);
                })
                .map(|()| Response::empty(204)),
            // A page says that it has the document open, again and again, and that it closed it.
            ("PUT" | "DELETE", ["docs", id, "open"]) if is_id(id) => {
                let Some(page) = request.param("page").filter(|page| is_page(page)) else {
                    return Response::error(400, "a page says which one it is with ?page=");
                };
                let done = if method == "PUT" {
                    let docs = store.docs();
                    docs.name_of(id).and_then(|_| {
                        (self.open().hold(&page, id, &self.address)).map_err(Refusal::from)
                    })
                } else {
                    self.open().close(&page, id);
                    Ok(())
                };
                done.map(|()| Response::empty(204))
            }
            ("GET", ["docs", id, "history"]) => store
                .history(id)
                .map(|versions| Response::json(200, &serde_json::json!({ "versions": versions }))),
            ("GET", ["docs", id, "at", rev]) => store
                .at(id, rev)
                .map(|bytes| Response::bytes(200, "application/octet-stream", bytes)),
            ("POST", ["docs", id, "restore"]) => {
                match (if_match, json_field(&request.body, "rev")) {
                    (Some(tag), Some(rev)) => store
                        .restore(id, tag, &rev, by, self.wrote("restored", by))
                        .map(saved),
                    (None, _) => {
                        return Response::error(428, "a restore says which version it replaces");
                    }
                    (_, None) => Err(Refusal::BadName("a restore needs {\"rev\": …}".to_owned())),
                }
            }
            (
                _,
                ["hello" | "docs" | "lint" | "search" | "events"]
                | ["docs", _]
                | ["docs", _, "history" | "restore" | "open"],
            ) => {
                return Response::error(405, format!("{method} is not a verb here"));
            }
            _ => Err(Refusal::NotFound),
        };
        result.unwrap_or_else(refused)
    }

    /// The page's own files, `index.html` at the root.
    fn page(&self, request: &Request) -> Response {
        if !matches!(request.method.as_str(), "GET" | "HEAD") {
            return Response::error(405, "the page is read only");
        }
        // The link to a document is the page with it open. A relative address, so that it holds
        // behind a proxy that serves the page under a path of its own.
        if let Some(id) = request.path.strip_prefix("/d/").filter(|id| is_id(id)) {
            return Response::empty(302).with("Location", &format!("../?open={id}"));
        }
        let Some(root) = &self.page else {
            return Response::bytes(
                404,
                "text/plain; charset=utf-8",
                b"grind serve has no page to serve: pass --page with a built ui_web/dist.\n"
                    .to_vec(),
            );
        };
        let Some(relative) = page_path(&request.path) else {
            return Response::error(404, "not found");
        };
        let path = root.join(&relative);
        let mut gz = path.clone().into_os_string();
        gz.push(".gz");
        let response = match accepts_gzip(request).then(|| std::fs::read(&gz)) {
            Some(Ok(bytes)) => Response::bytes(200, content_type(&relative), bytes)
                .with("Content-Encoding", "gzip"),
            _ => match std::fs::read(&path) {
                Ok(bytes) => Response::bytes(200, content_type(&relative), bytes),
                Err(_) => return Response::error(404, "not found"),
            },
        };
        response.with("Vary", "Accept-Encoding")
    }
}

fn guarded(response: Response) -> Response {
    response
        .with("X-Content-Type-Options", "nosniff")
        .with("X-Frame-Options", "DENY")
}

/// An event: `by` is there when the login in front of the server says who it was.
fn happened(what: &str, entry: &store::Entry, by: Option<&User>) -> serde_json::Value {
    let mut event = serde_json::json!({
        "what": what,
        "id": entry.id,
        "name": entry.name,
        "etag": entry.etag,
    });
    if let Some(user) = by {
        event["by"] = user.name().into();
    }
    event
}

/// Whether `text` is a name a page gives itself.
fn is_page(text: &str) -> bool {
    (1..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Whether `Accept-Encoding` lists gzip without `q=0`.
fn accepts_gzip(request: &Request) -> bool {
    request.header("Accept-Encoding").is_some_and(|value| {
        value.split(',').any(|coding| {
            let mut parts = coding.split(';').map(str::trim);
            let name = parts.next().unwrap_or("");
            let refused = parts.any(|p| {
                p.strip_prefix("q=")
                    .and_then(|q| q.parse::<f32>().ok())
                    .is_some_and(|q| q == 0.0)
            });
            (name.eq_ignore_ascii_case("gzip") || name == "*") && !refused
        })
    })
}

/// `user` is `None` when no header is trusted, and `Some(None)` when the trusted one is missing.
fn hello(store: &Store, user: Option<Option<&User>>) -> Response {
    let mut offers = vec!["store"];
    if store.has_history() {
        offers.push("history");
    }
    let mut hello = serde_json::json!({
        "protocol": PROTOCOL,
        "commit": grind_core::build_info::COMMIT,
        "build": grind_core::build_info::describe("grind serve", env!("CARGO_PKG_VERSION")),
        "offers": offers,
        // AGPL §13: whoever uses this over a network is offered its source.
        "source": env!("CARGO_PKG_REPOSITORY"),
    });
    if let Some(user) = user {
        hello["user"] = user.map(User::name).into();
    }
    Response::json(200, &hello)
}

fn docs_json(docs: &[store::Entry]) -> Response {
    Response::json(200, &serde_json::json!({ "docs": docs }))
}

fn saved(entry: store::Entry) -> Response {
    Response::json(200, &entry).with("ETag", &entry.etag)
}

fn refused(refusal: Refusal) -> Response {
    match refusal {
        Refusal::NotFound => Response::error(404, "no such document"),
        Refusal::Stale(now) => {
            Response::error(412, "somebody saved this document first").with("ETag", &now)
        }
        Refusal::Exists(name) => Response::error(409, format!("{name} already exists")),
        Refusal::BadName(why) => Response::error(400, why),
        Refusal::Unreadable(why) => Response::error(422, why),
        Refusal::NoHistory => Response::error(404, "this store keeps no history"),
        Refusal::Failed(why) => Response::error(500, why),
    }
}

fn json_field(body: &[u8], field: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    value.get(field)?.as_str().map(str::to_owned)
}

/// A request path as a path below the page's directory: decoded, and with no segment that could
/// climb out of it or reach a hidden file.
fn page_path(path: &str) -> Option<PathBuf> {
    let decoded = percent_decode(path)?;
    let mut out = PathBuf::new();
    for segment in decoded.split('/').filter(|s| !s.is_empty()) {
        if segment.starts_with('.') || segment.contains(['\\', '\0']) {
            return None;
        }
        out.push(segment);
    }
    if out.as_os_str().is_empty() {
        out.push("index.html");
    }
    Some(out)
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "ttf" => "font/ttf",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "aff" | "dic" | "txt" => "text/plain; charset=utf-8",
        "fods" => grind_core::DocumentKind::Spreadsheet.media_type(),
        "fodt" => grind_core::DocumentKind::Text.media_type(),
        _ => "application/octet-stream",
    }
}

/// Listen on `127.0.0.1` — there is no option for any other address — and answer until killed.
/// `ready` is told the port, which is the one that was free when `options.port` is 0.
pub fn serve(options: Options, ready: impl FnOnce(u16)) -> Result<(), String> {
    let mut server = Server::new(&options.dir, options.page, &options.hosts)?;
    server.anonymous = options.anonymous;
    if let Some(header) = &options.user_header {
        server.trust_user_header(header)?;
    }
    if options.history {
        server.keep_history()?;
    }
    let listener = tiny_http::Server::http(("127.0.0.1", options.port))
        .map_err(|e| format!("127.0.0.1:{}: {e}", options.port))?;
    let port = listener
        .server_addr()
        .to_ip()
        .map_or(options.port, |address| address.port());
    server.address = format!("http://127.0.0.1:{port}/");
    let server = Arc::new(server);
    ready(port);
    let answering = Arc::new(());
    for incoming in listener.incoming_requests() {
        let server = server.clone();
        // Held by the threads that answer, by this one, and once more to be handed on.
        let place = answering.clone();
        if Arc::strong_count(&place) >= MOST_AT_ONCE + 2 {
            let busy = tiny_http::Response::from_string("too many requests at once");
            // On a thread of its own: letting go of a request waits for the rest of its body, and
            // here everybody would wait with it.
            std::thread::spawn(move || incoming.respond(busy.with_status_code(503)));
            continue;
        }
        std::thread::spawn(move || answer(server, incoming, place));
    }
    Ok(())
}

/// `place` is held until the answer is given, and counted by [`serve`].
fn answer(server: Arc<Server>, mut incoming: tiny_http::Request, place: Arc<()>) {
    let mut request = Request::new(incoming.method().as_str(), incoming.url());
    request.headers = incoming
        .headers()
        .iter()
        .map(|h| (h.field.as_str().to_string(), h.value.as_str().to_owned()))
        .collect();
    let too_large = incoming.body_length().is_some_and(|n| n as u64 > LARGEST);
    let mut body = Vec::new();
    let read = incoming
        .as_reader()
        .take(LARGEST + 1)
        .read_to_end(&mut body);
    let response = match read {
        _ if too_large || body.len() as u64 > LARGEST => {
            Response::error(413, "a document that large is not taken")
        }
        Err(error) => Response::error(400, error.to_string()),
        Ok(_) if Server::is_listening(&request) => match server.listen(&request) {
            Ok((head, listening)) => {
                // The stream is over when the server is, and so does not hold it.
                drop(server);
                drop(place);
                // An error is the page that closed it.
                let _ = listening.answer(incoming, &head);
                return;
            }
            Err(refused) => refused,
        },
        Ok(_) => server.handle(&request.with_body(body)),
    };
    let mut reply = tiny_http::Response::from_data(response.body).with_status_code(response.status);
    for (name, value) in &response.headers {
        if let Ok(header) = tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()) {
            reply.add_header(header);
        }
    }
    if let Err(error) = incoming.respond(reply) {
        eprintln!("grind serve: {error}");
    }
}
