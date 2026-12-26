// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What this server does to its documents, told to the pages that listen: `GET api/v1/events`
//! (`doc/server.md` §11).

use std::io::Write;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::http::Response;

/// How long a stream says nothing. A proxy gives up on a silent answer after a minute, and a page
/// that went away is only found by writing to it.
const SILENCE: Duration = Duration::from_secs(15);

/// How many events wait for a page that does not take them; one more, and its stream ends. The
/// page asks again, and is told how its document is now.
const BEHIND: usize = 32;

struct Listener {
    key: u64,
    /// The one document it is told about; every one without.
    id: Option<String>,
    tell: SyncSender<String>,
}

#[derive(Default)]
struct Listeners {
    next: u64,
    all: Vec<Listener>,
}

#[derive(Default)]
pub(crate) struct Events(Arc<Mutex<Listeners>>);

fn locked(listeners: &Mutex<Listeners>) -> std::sync::MutexGuard<'_, Listeners> {
    listeners
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// An event as the stream carries one.
fn message(data: &serde_json::Value) -> String {
    format!("data: {data}\n\n")
}

impl Events {
    /// Tell whoever listens to the document `id`. Never waits for one of them.
    pub(crate) fn tell(&self, id: &str, data: &serde_json::Value) {
        let text = message(data);
        locked(&self.0).all.retain(|listener| {
            listener.id.as_deref().is_some_and(|only| only != id)
                || listener.tell.try_send(text.clone()).is_ok()
        });
    }

    /// Listen to one document, being told `first` how it is, or to all of them.
    pub(crate) fn listen(
        &self,
        id: Option<String>,
        first: Option<&serde_json::Value>,
    ) -> Listening {
        let (tell, heard) = sync_channel(BEHIND);
        if let Some(first) = first {
            // It has room for one.
            let _ = tell.try_send(message(first));
        }
        let mut listeners = locked(&self.0);
        let key = listeners.next;
        listeners.next += 1;
        listeners.all.push(Listener { key, id, tell });
        Listening {
            heard,
            key,
            of: Arc::downgrade(&self.0),
        }
    }
}

/// One page's side of the stream. It does not keep the server alive, and ends with it.
pub struct Listening {
    heard: Receiver<String>,
    key: u64,
    of: Weak<Mutex<Listeners>>,
}

impl Listening {
    /// The next piece of the stream, a comment when nothing happened within `patience`; `None`
    /// at its end.
    #[must_use]
    pub fn next(&self, patience: Duration) -> Option<String> {
        match self.heard.recv_timeout(patience) {
            Ok(text) => Some(text),
            Err(RecvTimeoutError::Timeout) => Some(":\n\n".to_owned()),
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Answer `incoming` with `head` and then what happens, until the page is gone or the server
    /// is. Written past `tiny_http`, which holds an answer back until 8 KiB of it are there.
    pub(crate) fn answer(
        &self,
        incoming: tiny_http::Request,
        head: &Response,
    ) -> std::io::Result<()> {
        // HTTP/1.0 has no chunks: there the end of the connection is the end of the answer.
        let chunked = *incoming.http_version() >= (1, 1);
        self.write(&mut incoming.into_writer(), head, chunked, SILENCE)
    }

    fn write(
        &self,
        to: &mut dyn Write,
        head: &Response,
        chunked: bool,
        silence: Duration,
    ) -> std::io::Result<()> {
        write!(to, "HTTP/1.1 {} OK\r\n", head.status)?;
        for (name, value) in &head.headers {
            write!(to, "{name}: {value}\r\n")?;
        }
        to.write_all(if chunked {
            b"Transfer-Encoding: chunked\r\n\r\n"
        } else {
            b"Connection: close\r\n\r\n"
        })?;
        to.flush()?;
        while let Some(text) = self.next(silence) {
            if chunked {
                write!(to, "{:x}\r\n{text}\r\n", text.len())?;
            } else {
                to.write_all(text.as_bytes())?;
            }
            to.flush()?;
        }
        if chunked {
            to.write_all(b"0\r\n\r\n")?;
        }
        to.flush()
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        if let Some(listeners) = self.of.upgrade() {
            locked(&listeners).all.retain(|l| l.key != self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Duration = Duration::ZERO;

    #[test]
    fn a_page_that_went_away_is_forgotten_and_one_that_lags_is_let_go() {
        let events = Events::default();
        let said = serde_json::json!({ "id": "a" });
        let (gone, slow) = (events.listen(None, None), events.listen(None, None));
        drop(gone);
        assert_eq!(locked(&events.0).all.len(), 1);
        for _ in 0..=BEHIND {
            events.tell("a", &said);
        }
        assert!(locked(&events.0).all.is_empty());
        // It still gets what was waiting for it, and then the end.
        for _ in 0..BEHIND {
            assert_eq!(slow.next(NOW).as_deref(), Some("data: {\"id\":\"a\"}\n\n"));
        }
        assert_eq!(slow.next(NOW), None);
    }

    /// A page that takes `left` writes and is then gone.
    struct Page {
        left: usize,
        got: Vec<u8>,
    }

    impl Write for Page {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.left = (self.left.checked_sub(1)).ok_or(std::io::ErrorKind::BrokenPipe)?;
            self.got.extend(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_silent_stream_finds_out_that_its_page_is_gone() {
        let events = Events::default();
        let listening = events.listen(None, Some(&serde_json::json!({})));
        let head = Response::bytes(200, "text/event-stream", Vec::new());
        let mut page = Page {
            left: 40,
            got: Vec::new(),
        };
        let ended = listening.write(&mut page, &head, true, NOW);
        assert_eq!(ended.unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
        let got = String::from_utf8(page.got).unwrap();
        assert!(
            got.starts_with(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                 Transfer-Encoding: chunked\r\n\r\na\r\ndata: {}\n\n\r\n3\r\n:\n\n\r\n"
            ),
            "{got}"
        );
        drop(listening);
        assert!(locked(&events.0).all.is_empty());
    }

    #[test]
    fn a_stream_ends_with_its_server() {
        let events = Events::default();
        let listening = events.listen(Some("a".to_owned()), None);
        events.tell("b", &serde_json::json!({}));
        assert_eq!(listening.next(NOW).as_deref(), Some(":\n\n"));
        drop(events);
        assert_eq!(listening.next(NOW), None);
    }
}
