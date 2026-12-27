// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A document kept typeset while it is open, for a window that shows and edits its pages
//! (`doc/page-model.md`). The pages are set when first asked for after a change and held
//! until the next; nothing is stored in the document.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use grind_text::App;

use crate::ops::Document;
use crate::{Fonts, Typesetter, text};

/// How a document's fonts are found, given the characters it uses.
type Look = fn(&App, &[char]) -> Fonts;

/// One open document's pages and the typesetter that set them. A shell tells it of every
/// change ([`Session::changed`], from its observer) and asks for the pages when it draws.
pub struct Session {
    /// `None` for only the faces built into grind, never the machine's: the same pages anywhere.
    look: Option<Look>,
    /// The typesetter, and the families the document named when its fonts were looked up.
    setter: RefCell<Option<(Vec<String>, Rc<Typesetter>)>>,
    /// The families the document names, read again after a change: reading them walks every
    /// paragraph, and a window asks on every paint.
    named: RefCell<Option<Rc<[String]>>>,
    set: RefCell<Option<Rc<Document>>>,
    /// The room a window has for a document without paper ([`Session::set_room`]).
    room: Cell<Option<f64>>,
    /// The column `set`'s pages were set in, if in one.
    column: Cell<Option<f64>>,
    /// The pages as they were before the last change, whose unchanged pages the next setting
    /// copies rather than draws ([`crate::text::typeset_after`]).
    previous: RefCell<Option<Rc<Document>>>,
    /// Every character fonts were looked up again for, having had no glyph: typed after the
    /// document opened, say. Each is looked for once.
    sought: RefCell<std::collections::BTreeSet<char>>,
}

/// A document's pages set where no window waits for them, on a worker thread, for the window's
/// own [`Session`] to take over ([`Session::adopt`]).
pub struct Prepared {
    named: Vec<String>,
    setter: Typesetter,
    set: Document,
    sought: std::collections::BTreeSet<char>,
}

impl Prepared {
    /// Set `app`'s pages as [`Session::document`] sets them, `bundled` as in [`Session::new`].
    #[must_use]
    pub fn new(app: &App, bundled: bool) -> Self {
        let session = Session::new(bundled);
        let set = session.document(app);
        let (named, setter) = session
            .setter
            .take()
            .expect("the pages were set with a typesetter");
        session.set.take();
        Prepared {
            named,
            setter: Rc::into_inner(setter).expect("nothing else holds this session's typesetter"),
            set: Rc::unwrap_or_clone(set),
            sought: session.sought.take(),
        }
    }
}

impl Session {
    #[must_use]
    pub fn new(bundled: bool) -> Self {
        Session {
            look: (!bundled).then_some(crate::fonts_using),
            setter: RefCell::new(None),
            named: RefCell::new(None),
            set: RefCell::new(None),
            room: Cell::new(None),
            column: Cell::new(None),
            previous: RefCell::new(None),
            sought: RefCell::default(),
        }
    }

    /// Show the document `prepared` was set from, which the window's `App` has taken over
    /// ([`App::take_over`]).
    pub fn adopt(&self, prepared: Prepared) {
        self.column.set(None);
        self.named.replace(None);
        self.previous.replace(None);
        self.sought.replace(prepared.sought);
        self.setter
            .replace(Some((prepared.named, Rc::new(prepared.setter))));
        self.set.replace(Some(Rc::new(prepared.set)));
    }

    /// The document changed: its pages are set again when next asked for.
    // ponytail: an edit to a heading, a list's numbering, a table cell or a picture, or one
    // adding or removing a list item, paginates the whole document again (150–300 ms for 560
    // pages), every measurement and unchanged layout kept. Re-cut those from near the edit too
    // when that is too slow (`doc/page-model.md`).
    pub fn changed(&self) {
        self.named.replace(None);
        if let Some(set) = self.set.take() {
            self.previous.replace(Some(set));
        }
    }

    /// The typesetter for `app`'s document: a new one when the document names a family its
    /// fonts were not looked up for.
    pub fn typesetter(&self, app: &App) -> Rc<Typesetter> {
        let named = self.named(app);
        if let Some((known, setter)) = self.setter.borrow().as_ref()
            && named.iter().all(|family| known.contains(family))
        {
            return setter.clone();
        }
        let fonts = self
            .look
            .map_or_else(Fonts::bundled, |look| self.looked_up(app, look));
        let setter = Rc::new(Typesetter::new(fonts));
        self.setter.replace(Some((named.to_vec(), setter.clone())));
        self.set.replace(None);
        // Pages drawn in other faces are no pages to copy.
        self.previous.replace(None);
        setter
    }

    fn named(&self, app: &App) -> Rc<[String]> {
        if self.look.is_none() {
            return Rc::new([]);
        }
        self.named
            .borrow_mut()
            .get_or_insert_with(|| crate::families(app).into())
            .clone()
    }

    /// The fonts for `app` on this machine, every character it uses marked as looked for.
    fn looked_up(&self, app: &App, look: Look) -> Fonts {
        let used = crate::characters(app);
        self.sought.borrow_mut().extend(used.iter().copied());
        look(app, &used)
    }

    /// The window has `points` across for text. From then on a Markdown document is set without
    /// paper, in one column that wide up to a reading measure; a session that is never told keeps
    /// the pages it would print on.
    pub fn set_room(&self, points: f64) {
        self.room.set(Some(points));
    }

    /// The document's pages as they are now.
    pub fn document(&self, app: &App) -> Rc<Document> {
        let setter = self.typesetter(app);
        let column = (self.room.get())
            .filter(|_| app.is_markdown())
            .map(text::column::measure);
        if column != self.column.replace(column) {
            self.changed();
        }
        let options = text::Options {
            column,
            ..text::Options::default()
        };
        if let Some(set) = self.set.borrow().as_ref() {
            return set.clone();
        }
        let previous = self.previous.take();
        let mut set = text::typeset_after(app, &setter, &options, previous.as_deref());
        // A character no face had, not looked for since the fonts were: look again, once. A page
        // copied from the setting before was looked at when it was drawn.
        let copied: std::collections::HashSet<u64> = previous
            .iter()
            .flat_map(|p| p.keys.iter().copied())
            .collect();
        let drawn = set
            .pages
            .iter()
            .zip(&set.keys)
            .filter(|(_, key)| !copied.contains(key))
            .map(|(page, _)| &**page);
        let new: Vec<char> = missing(drawn)
            .into_iter()
            .filter(|&c| self.sought.borrow_mut().insert(c))
            .collect();
        if let Some(look) = self.look
            && !new.is_empty()
        {
            let setter = Rc::new(Typesetter::new(self.looked_up(app, look)));
            self.setter
                .replace(Some((self.named(app).to_vec(), setter.clone())));
            set = text::typeset(app, &setter, &options);
        }
        let set = Rc::new(set);
        self.set.replace(Some(set.clone()));
        set
    }
}

/// The characters drawn as a face's empty box, `.notdef`.
fn missing<'a>(pages: impl Iterator<Item = &'a crate::ops::Page>) -> Vec<char> {
    pages
        .flat_map(|page| &page.ops)
        .filter_map(|op| match op {
            crate::ops::Op::Text { glyphs, text, .. } => Some(
                glyphs
                    .iter()
                    .filter(|glyph| glyph.id == 0)
                    .filter_map(|glyph| text.get(glyph.text.clone()))
                    .flat_map(str::chars)
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_text::{BlockKind, Caret};

    #[test]
    fn a_character_no_face_has_is_found_where_it_is_drawn_as_a_box() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "a\u{E000}b ☿").unwrap();
        let session = Session::new(true);
        assert_eq!(
            missing(session.document(&app).pages.iter().map(|page| &**page)),
            ['\u{E000}'],
            "☿ has a fallback"
        );
    }

    /// What draws nothing anyway needs no face: a space or a control character set as `.notdef`.
    #[test]
    fn a_space_no_face_has_is_not_missing() {
        let app = App::new();
        app.set_text(0, "x").unwrap();
        let session = Session::new(true);
        let mut page = (*session.document(&app).pages[0]).clone();
        for op in &mut page.ops {
            if let crate::ops::Op::Text { glyphs, text, .. } = op {
                *text = "\u{2003}\u{7}☿".into();
                let glyph = glyphs[0].clone();
                let at = |text| crate::metrics::Glyph {
                    id: 0,
                    text,
                    ..glyph.clone()
                };
                *glyphs = vec![at(0..3), at(3..4), at(4..7)];
            }
        }
        assert_eq!(missing([&page].into_iter()), ['☿']);
    }

    /// A character typed that no face has is looked for on the machine once, and only once.
    #[cfg(feature = "system-fonts")]
    #[test]
    fn a_character_typed_later_is_looked_for_once() {
        use crate::fonts::made;
        use std::cell::RefCell;
        thread_local!(static LOOKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) });
        fn look(app: &App, used: &[char]) -> Fonts {
            LOOKED.with_borrow_mut(|looked| looked.push(used.iter().collect()));
            crate::fonts_from(app, used, || {
                made::installed("typed", &[made::font("Symbola", '\u{E00F}')])
            })
        }
        let session = Session {
            look: Some(look),
            ..Session::new(true)
        };
        let app = App::new();
        app.set_text(0, "a\u{E001}").unwrap();
        let typed = |text: &str| {
            app.insert_text(
                Caret {
                    block: 0,
                    offset: 0,
                },
                text,
            )
            .unwrap();
            session.changed();
            let set = session.document(&app);
            missing(set.pages.iter().map(|page| &**page))
        };
        assert_eq!(typed("b"), ['\u{E001}']);
        assert_eq!(LOOKED.take(), ["ab\u{E001}"], "as the document opens");
        assert_eq!(typed("c"), ['\u{E001}']);
        assert_eq!(LOOKED.take(), [""; 0], "looked for already");
        assert_eq!(typed("\u{E00F}"), ['\u{E001}'], "found");
        assert_eq!(LOOKED.take(), ["abc\u{E001}\u{E00F}"]);
        assert_eq!(typed("\u{E002}"), ['\u{E002}', '\u{E001}']);
        assert_eq!(LOOKED.take().len(), 1);
        assert_eq!(typed("d"), ['\u{E002}', '\u{E001}']);
        assert_eq!(LOOKED.take(), [""; 0]);
    }

    #[test]
    fn the_pages_are_held_until_the_document_changes() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "one").unwrap();
        let session = Session::new(true);
        let first = session.document(&app);
        assert!(Rc::ptr_eq(&first, &session.document(&app)), "set once");
        app.insert_text(
            Caret {
                block: 0,
                offset: 3,
            },
            " two",
        )
        .unwrap();
        session.changed();
        let second = session.document(&app);
        assert!(!Rc::ptr_eq(&first, &second));
        assert_ne!(first.pages[0].ops, second.pages[0].ops);
        assert!(
            Rc::ptr_eq(&session.typesetter(&app), &session.typesetter(&app)),
            "one typesetter, so what it measured is kept"
        );
    }

    /// Pages set on a worker thread are the ones the window shows, the open's own notification
    /// included, endnotes or not; an edit after it sets them again.
    #[test]
    fn pages_set_on_another_thread_are_taken_over_and_kept() {
        for endnotes in [false, true] {
            let (opened, prepared) = std::thread::spawn(move || {
                let app = App::new();
                app.insert(0, BlockKind::Paragraph, "one two").unwrap();
                if endnotes {
                    let at = Caret {
                        block: 0,
                        offset: 3,
                    };
                    app.insert_note(at, true, "A note.").unwrap();
                }
                let prepared = Prepared::new(&app, true);
                (app, prepared)
            })
            .join()
            .unwrap();
            let pages = prepared.set.pages.clone();
            let app = App::new();
            app.take_over(opened).unwrap();
            let session = Session::new(true);
            session.adopt(prepared);
            session.changed();
            let shown = session.document(&app);
            assert_eq!(shown.pages.len(), pages.len());
            for (shown, set) in shown.pages.iter().zip(&pages) {
                assert!(
                    std::sync::Arc::ptr_eq(shown, set),
                    "not drawn again, endnotes: {endnotes}"
                );
            }
            let start = Caret {
                block: 0,
                offset: 0,
            };
            app.insert_text(start, "zero ").unwrap();
            session.changed();
            assert_ne!(session.document(&app).pages[0].ops, pages[0].ops);
        }
    }

    #[test]
    fn an_edit_on_one_page_leaves_the_others_as_they_were_drawn() {
        let app = App::new();
        let paragraph = "All work and no play makes a dull document. ".repeat(40);
        for at in 0..8 {
            app.insert(at, BlockKind::Paragraph, &paragraph).unwrap();
        }
        let session = Session::new(true);
        let before = session.document(&app);
        assert!(before.pages.len() >= 3);
        // The last paragraph grows by a word: the pages before it are what they were.
        let last = app.block_count() - 2;
        app.insert_text(
            Caret {
                block: last,
                offset: 0,
            },
            "Still ",
        )
        .unwrap();
        session.changed();
        let after = session.document(&app);
        assert_eq!(before.pages[0], after.pages[0]);
        assert_ne!(before.pages.last(), after.pages.last());
    }
}
