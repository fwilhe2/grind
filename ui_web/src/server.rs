// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The server behind the page, when there is one (`doc/server.md`): `grind serve`, found by
//! asking `api/v1/hello` beside the page and never assumed. Every request is to a path relative
//! to the page's own address — **the one module that sends anything but a plain GET**, held to
//! that by `cli/tests/local_only.rs`.

use grind_core::{said, tr, tr_n};

use js_sys::{JSON, Reflect, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{EventSource, MessageEvent};

/// Where every request goes, relative to the page.
const API: &str = "api/v1/";
/// What this page speaks; a server speaking another is no server.
const PROTOCOL: f64 = 2.0;

/// What a server said it can do.
#[derive(Clone, Debug)]
pub struct Offers {
    pub history: bool,
    pub who: Who,
}

/// Who the server takes this page's person to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// The login in front of it says so, and saves are committed under this name.
    Named(String),
    /// It wants a name from the login and got none, so it refuses every save.
    Nobody,
    /// It does not ask.
    Unasked,
}

impl Who {
    /// `hello`'s `user`: a name, `null`, or not there at all.
    fn of(hello: &JsValue) -> Who {
        match Reflect::get(hello, &"user".into()) {
            Ok(user) if !user.is_undefined() => user.as_string().map_or(Who::Nobody, Who::Named),
            _ => Who::Unasked,
        }
    }

    /// The library's line about it. `preferred` is the name in this page's own settings, which
    /// the server never hears of.
    pub fn line(&self, preferred: Option<&str>) -> Option<String> {
        match self {
            Who::Named(name) => Some(tr!("You save as {name}.", name = name)),
            Who::Nobody => Some(
                tr!("The server was not told who you are, so nothing can be saved to it.")
                    .to_owned(),
            ),
            Who::Unasked => preferred.map(|name| {
                tr!(
                    "Your name in Preferences is {name}. The server does not record it.",
                    name = name
                )
            }),
        }
    }
}

/// A document in the server's library.
#[derive(Clone, Debug)]
pub struct Doc {
    pub id: String,
    pub name: String,
    pub etag: String,
    /// Why the write this answers is not in the server's history.
    pub behind: Option<String>,
}

/// Places in the library's documents, each opened by a click.
#[derive(Clone, Debug)]
pub struct Found {
    /// How much there is, as the pane's heading says it.
    pub summary: String,
    pub places: Vec<Place>,
}

/// A place in a document, and what is said about it.
#[derive(Clone, Debug)]
pub struct Place {
    pub id: String,
    pub name: String,
    /// The address, as the document's own kind spells one; empty for the document as a whole.
    pub at: String,
    pub says: String,
}

/// One earlier version of a document.
#[derive(Clone, Debug)]
pub struct Version {
    pub rev: String,
    pub author: String,
    pub date: String,
    pub subject: String,
}

/// Why a request was not done.
pub enum Refused {
    /// Somebody saved first.
    Stale,
    /// The document is no longer there.
    Gone,
    Said(String),
}

impl Refused {
    pub fn why(&self) -> String {
        match self {
            Refused::Stale => tr!("somebody saved it first").to_owned(),
            Refused::Gone => tr!("it is no longer on the server").to_owned(),
            Refused::Said(why) => why.clone(),
        }
    }
}

impl From<String> for Refused {
    fn from(message: String) -> Self {
        Refused::Said(message)
    }
}

struct Reply {
    status: u16,
    etag: Option<String>,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Option<JsValue> {
        JSON::parse(std::str::from_utf8(&self.body).ok()?).ok()
    }

    /// The server's `{"error": …}`, or the status when it said nothing.
    fn error(&self) -> String {
        self.json()
            .and_then(|v| string(&v, "error"))
            .unwrap_or_else(|| tr!("the server answered {status}", status = self.status))
    }
}

async fn request(
    method: &str,
    path: &str,
    if_match: Option<&str>,
    body: Option<&[u8]>,
) -> Result<Reply, String> {
    let window = web_sys::window().ok_or("no window")?;
    let init = web_sys::RequestInit::new();
    init.set_method(method);
    let headers = js_sys::Object::new();
    // What tells the server a write is this page's and not a form on another site.
    let _ = Reflect::set(&headers, &"X-Grind-Request".into(), &"1".into());
    if let Some(tag) = if_match {
        let _ = Reflect::set(&headers, &"If-Match".into(), &tag.into());
    }
    init.set_headers(&headers);
    // What a page says as it goes away is sent all the same.
    if method == "DELETE" {
        let _ = Reflect::set(&init, &"keepalive".into(), &true.into());
    }
    if let Some(body) = body {
        init.set_body(&Uint8Array::from(body));
    }
    let unreachable = |_| tr!("the server did not answer").to_owned();
    let response = JsFuture::from(window.fetch_with_str_and_init(&format!("{API}{path}"), &init))
        .await
        .map_err(unreachable)?;
    let response: web_sys::Response = response.dyn_into().map_err(|_| "not a response")?;
    let buffer = JsFuture::from(response.array_buffer().map_err(unreachable)?)
        .await
        .map_err(unreachable)?;
    Ok(Reply {
        status: response.status(),
        etag: response.headers().get("ETag").ok().flatten(),
        body: Uint8Array::new(&buffer).to_vec(),
    })
}

fn string(value: &JsValue, key: &str) -> Option<String> {
    Reflect::get(value, &key.into()).ok()?.as_string()
}

fn list_of(value: &JsValue, key: &str) -> Vec<JsValue> {
    Reflect::get(value, &key.into())
        .ok()
        .and_then(|v| v.dyn_into::<js_sys::Array>().ok())
        .map_or_default(|a| a.iter().collect())
}

fn doc(value: &JsValue) -> Option<Doc> {
    Some(Doc {
        id: string(value, "id")?,
        name: string(value, "name")?,
        etag: string(value, "etag")?,
        behind: string(value, "behind"),
    })
}

fn path_segment(text: &str) -> String {
    String::from(js_sys::encode_uri_component(text))
}

/// Ask whether a server is there. `Err` is a server of another build, which the page then does
/// not talk to; `Ok(None)` is no server at all, the page as it always was.
pub async fn probe() -> Result<Option<Offers>, String> {
    let Ok(reply) = request("GET", "hello", None, None).await else {
        return Ok(None);
    };
    let Some(hello) = reply.json().filter(|_| reply.status == 200) else {
        return Ok(None);
    };
    let protocol = Reflect::get(&hello, &"protocol".into())
        .ok()
        .and_then(|v| v.as_f64());
    if protocol != Some(PROTOCOL) {
        return Ok(None);
    }
    if string(&hello, "commit").as_deref() != Some(grind_core::build_info::COMMIT) {
        return Err(tr!("This page and the server are different builds of grind — reload the page to talk to the server").to_owned());
    }
    let offers = list_of(&hello, "offers");
    Ok(Some(Offers {
        history: offers
            .iter()
            .any(|o| o.as_string().as_deref() == Some("history")),
        who: Who::of(&hello),
    }))
}

pub async fn list() -> Result<Vec<Doc>, String> {
    let reply = request("GET", "docs", None, None).await?;
    match (reply.status, reply.json()) {
        (200, Some(json)) => Ok(list_of(&json, "docs").iter().filter_map(doc).collect()),
        _ => Err(reply.error()),
    }
}

/// `grind lint` over every document of the library.
pub async fn lint() -> Result<Found, String> {
    let reply = request("GET", "lint", None, None).await?;
    match (reply.status, reply.json()) {
        (200, Some(json)) => Ok(checked(&json)),
        _ => Err(reply.error()),
    }
}

/// Every place the library's documents say `query`.
pub async fn search(query: &str) -> Result<Found, String> {
    let path = format!("search?q={}", path_segment(query));
    let reply = request("GET", &path, None, None).await?;
    match (reply.status, reply.json()) {
        (200, Some(json)) => Ok(found(&json, query)),
        _ => Err(reply.error()),
    }
}

fn found(answer: &JsValue, query: &str) -> Found {
    let places: Vec<Place> = list_of(answer, "hits")
        .iter()
        .filter_map(|hit| {
            Some(Place {
                id: string(hit, "id")?,
                name: string(hit, "name")?,
                at: string(hit, "at")?,
                says: string(hit, "text")?,
            })
        })
        .collect();
    let more = Reflect::get(answer, &"truncated".into()).is_ok_and(|t| t.is_truthy());
    let mut summary = match places.len() {
        0 => tr!("No document says “{query}”", query = query),
        n if more => tr!(
            "The first {n} places that say “{query}”",
            n = n,
            query = query
        ),
        n => tr_n!(
            "{count} place says “{query}”",
            "{count} places say “{query}”",
            n,
            query = query
        ),
    };
    let unread: Vec<String> = list_of(answer, "unread")
        .iter()
        .filter_map(|doc| string(doc, "name"))
        .collect();
    if !unread.is_empty() {
        summary = tr!(
            "{found}. Not readable: {names}",
            found = summary,
            names = unread.join(", ")
        );
    }
    Found { summary, places }
}

fn checked(answer: &JsValue) -> Found {
    let mut places = Vec::new();
    let docs = list_of(answer, "docs");
    for doc in &docs {
        let (Some(id), Some(name)) = (string(doc, "id"), string(doc, "name")) else {
            continue;
        };
        let place = |at: String, says: String| Place {
            id: id.clone(),
            name: name.clone(),
            at,
            says,
        };
        if let Some(error) = string(doc, "error") {
            places.push(place(
                String::new(),
                tr!("cannot be read: {error}", error = error),
            ));
        }
        for finding in list_of(doc, "diagnostics") {
            let field = |key| string(&finding, key).unwrap_or_default();
            let says = format!("{}: {}", said(&field("severity")), field("message"));
            places.push(place(field("at"), says));
        }
    }
    let read = Reflect::get(answer, &"checked".into())
        .ok()
        .and_then(|n| n.as_f64())
        .unwrap_or(0.0);
    let summary = match places.len() {
        0 => tr_n!(
            "Checked {count} document: no problems found",
            "Checked {count} documents: no problems found",
            read as usize
        ),
        1 => tr!("1 finding").to_owned(),
        n => tr!(
            "{n} findings in {documents} documents",
            n = n,
            documents = docs.len()
        ),
    };
    Found { summary, places }
}

/// The bytes and the version they are.
pub async fn get(id: &str) -> Result<(Vec<u8>, String), Refused> {
    let reply = request("GET", &format!("docs/{}", path_segment(id)), None, None).await?;
    match (reply.status, reply.etag.clone()) {
        (200, Some(tag)) => Ok((reply.body, tag)),
        _ => Err(refused(&reply)),
    }
}

/// How often the page says again that it has its document open, in milliseconds. The server
/// believes it for three minutes (`server/src/lock.rs`).
pub const STILL_OPEN: i32 = 60_000;

thread_local! {
    /// This page, among all that the server hears from.
    static PAGE: String = {
        let part = || (js_sys::Math::random() * f64::from(u32::MAX)) as u32;
        format!("{:08x}{:08x}", part(), part())
    };
}

/// Say that this page has the document open, so that no `grind` command writes over it meanwhile.
/// Whether the server heard is no matter: a save is checked against the version it replaces.
pub async fn opened(id: String) {
    let _ = request("PUT", &open_path(&id), None, None).await;
}

/// Say that it does not any more.
pub async fn closed(id: String) {
    let _ = request("DELETE", &open_path(&id), None, None).await;
}

fn open_path(id: &str) -> String {
    let page = PAGE.with(String::clone);
    format!("docs/{}/open?page={page}", path_segment(id))
}

/// Something that became of a document.
#[derive(Clone, Debug)]
pub struct Happened {
    pub id: String,
    /// The document since; `None` when it is gone.
    pub now: Option<Doc>,
    /// Who did it, when the login in front of the server says.
    pub by: Option<String>,
}

/// What the server says about one document as it happens, the first how it is now. The browser
/// asks again by itself when the connection breaks. Dropping it closes the stream.
pub struct Events {
    pub id: String,
    source: EventSource,
    _heard: Closure<dyn FnMut(MessageEvent)>,
}

impl Events {
    /// Whether the browser still has it, which it lets go of when a proxy answers in the
    /// server's place.
    pub fn is_open(&self) -> bool {
        self.source.ready_state() != EventSource::CLOSED
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        self.source.set_onmessage(None);
        self.source.close();
    }
}

/// Listen to what becomes of the document `id`. `None` where the browser cannot, which leaves
/// the other's save to be found by the next one.
pub fn events(id: String, heard: impl Fn(Happened) + 'static) -> Option<Events> {
    let path = format!("events?doc={}", path_segment(&id));
    let source = EventSource::new(&format!("{API}{path}")).ok()?;
    let heard = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        let said = event.data().as_string().and_then(|t| JSON::parse(&t).ok());
        if let Some((said, id)) = said.and_then(|said| Some((said.clone(), string(&said, "id")?))) {
            let now = doc(&said);
            let by = string(&said, "by");
            heard(Happened { id, now, by });
        }
    });
    source.set_onmessage(Some(heard.as_ref().unchecked_ref()));
    Some(Events {
        id,
        source,
        _heard: heard,
    })
}

/// Save over the version `etag`. The new version on success.
pub async fn put(id: &str, etag: &str, bytes: &[u8]) -> Result<Doc, Refused> {
    let path = format!("docs/{}", path_segment(id));
    let reply = request("PUT", &path, Some(etag), Some(bytes)).await?;
    written(reply)
}

fn written(reply: Reply) -> Result<Doc, Refused> {
    match reply.status {
        200 | 201 => reply
            .json()
            .as_ref()
            .and_then(doc)
            .ok_or_else(|| Refused::Said(reply.error())),
        _ => Err(refused(&reply)),
    }
}

fn refused(reply: &Reply) -> Refused {
    match reply.status {
        412 => Refused::Stale,
        404 => Refused::Gone,
        _ => Refused::Said(reply.error()),
    }
}

pub async fn create(name: &str, bytes: &[u8]) -> Result<Doc, String> {
    let path = format!("docs?name={}", path_segment(name));
    let reply = request("POST", &path, None, Some(bytes)).await?;
    written(reply).map_err(|refused| refused.why())
}

pub async fn rename(id: &str, etag: &str, name: &str) -> Result<Doc, Refused> {
    let body = JSON::stringify(&js_object(&[("name", name)])).map_or_default(String::from);
    let path = format!("docs/{}", path_segment(id));
    written(request("PATCH", &path, Some(etag), Some(body.as_bytes())).await?)
}

pub async fn delete(id: &str, etag: &str) -> Result<(), Refused> {
    let path = format!("docs/{}", path_segment(id));
    let reply = request("DELETE", &path, Some(etag), None).await?;
    match reply.status {
        204 => Ok(()),
        _ => Err(refused(&reply)),
    }
}

pub async fn history(id: &str) -> Result<Vec<Version>, String> {
    let path = format!("docs/{}/history", path_segment(id));
    let reply = request("GET", &path, None, None).await?;
    let Some(json) = reply.json().filter(|_| reply.status == 200) else {
        return Err(reply.error());
    };
    Ok(list_of(&json, "versions")
        .iter()
        .filter_map(|v| {
            Some(Version {
                rev: string(v, "rev")?,
                author: string(v, "author")?,
                date: string(v, "date")?,
                subject: string(v, "subject")?,
            })
        })
        .collect())
}

pub async fn at(id: &str, rev: &str) -> Result<Vec<u8>, String> {
    let path = format!("docs/{}/at/{}", path_segment(id), path_segment(rev));
    let reply = request("GET", &path, None, None).await?;
    match reply.status {
        200 => Ok(reply.body),
        _ => Err(reply.error()),
    }
}

/// Put `rev` back as the current version, over the version `etag`.
pub async fn restore(id: &str, etag: &str, rev: &str) -> Result<Doc, Refused> {
    let body = JSON::stringify(&js_object(&[("rev", rev)])).map_or_default(String::from);
    let path = format!("docs/{}/restore", path_segment(id));
    written(request("POST", &path, Some(etag), Some(body.as_bytes())).await?)
}

fn js_object(pairs: &[(&str, &str)]) -> JsValue {
    let object = js_sys::Object::new();
    for (key, value) in pairs {
        let _ = Reflect::set(&object, &(*key).into(), &(*value).into());
    }
    object.into()
}

/// A version's name in the palette: when, what, who.
pub fn describe(version: &Version) -> String {
    let when = version
        .date
        .get(..16)
        .unwrap_or(&version.date)
        .replace('T', " ");
    format!("{when} · {} · {}", version.subject, version.author)
}

/// The name a version opens under: the document's own, with the commit before the extension, so
/// a download keeps the form.
pub fn version_name(name: &str, rev: &str) -> String {
    let short = rev.get(..7).unwrap_or(rev);
    let file = name.rsplit('/').next().unwrap_or(name);
    match file.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem} @ {short}.{ext}"),
        None => format!("{file} @ {short}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_says_who_saves() {
        let named = Who::Named("anna".to_owned());
        assert_eq!(named.line(Some("Ben")).unwrap(), "You save as anna.");
        let nobody = Who::Nobody.line(Some("Ben")).unwrap();
        assert!(nobody.contains("nothing can be saved") && !nobody.contains("Ben"));
        let preferred = Who::Unasked.line(Some("Ben")).unwrap();
        assert!(preferred.contains("Ben") && preferred.contains("does not record it"));
        assert_eq!(Who::Unasked.line(None), None);
    }

    #[test]
    fn a_version_opens_under_its_documents_name() {
        let rev = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            version_name("letters/plan.fods", rev),
            "plan @ 0123456.fods"
        );
        assert_eq!(
            describe(&Version {
                rev: rev.to_owned(),
                author: "Test".to_owned(),
                date: "2026-11-08T09:30:12+01:00".to_owned(),
                subject: "Save plan.fods".to_owned(),
            }),
            "2026-11-08 09:30 · Save plan.fods · Test"
        );
    }
}
