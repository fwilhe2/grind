// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A tape shown as a notebook: one editable row per line and a blank row after the last, where
//! Enter opens a fresh row under the one it commits. Which row the caret goes to after a key is
//! decided here, so every client's tape moves alike (`doc/calc.md` §7).

use crate::formula::assist::{self, Assist, Piece};
use crate::{Result, Tape, TapeSpan};
use grind_core::tr;

/// A row of the notebook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// Line `n`, 0-based.
    Line(usize),
    /// A blank row that becomes line `n` when something is typed into it: the one after the last
    /// line, or one Enter opened.
    Blank(usize),
}

/// What a key asks of the row the caret is on, with what the row holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Commit, and open a blank row under it.
    Enter,
    Up,
    Down,
    /// Backspace in an empty row: the line goes, and the caret to the end of the one above.
    Erase,
}

#[derive(Clone, Debug, Default)]
pub struct Notebook {
    /// The blank row Enter opened, which exists while the caret is on it. Past the last line it is
    /// the blank row at the end.
    opened: Option<usize>,
}

impl Notebook {
    /// The rows in order: each line, the row Enter opened, and the blank row at the end.
    #[must_use]
    pub fn rows(&self, tape: &Tape) -> Vec<Row> {
        let len = tape.len();
        let mut rows = Vec::with_capacity(len + 2);
        for at in 0..len {
            if self.opened == Some(at) {
                rows.push(Row::Blank(at));
            }
            rows.push(Row::Line(at));
        }
        rows.push(Row::Blank(len));
        rows
    }

    /// The handle a row shows: `#n` for a line and for the row at the end, `+` for an opened one.
    #[must_use]
    pub fn label(row: Row, tape: &Tape) -> String {
        match row {
            Row::Line(at) => format!("#{}", at + 1),
            Row::Blank(at) if at >= tape.len() => format!("#{}", at + 1),
            Row::Blank(_) => "+".to_owned(),
        }
    }

    /// What `row` holds before anything is typed into it.
    #[must_use]
    pub fn text(row: Row, tape: &Tape) -> String {
        match row {
            Row::Line(at) => tape
                .lines()
                .get(at)
                .map_or_else(String::new, |l| l.text.clone()),
            Row::Blank(_) => String::new(),
        }
    }

    /// Write what `row` holds, as the caret leaves it: a changed line is edited, an emptied one
    /// deleted, and a blank row with something in it becomes a line. Answers what happened.
    /// Leaving closes an opened row either way.
    pub fn commit(&mut self, tape: &mut Tape, row: Row, text: &str) -> Result<Done> {
        let done = match row {
            Row::Line(at) if text.trim().is_empty() => {
                tape.delete(at)?;
                Done::Deleted
            }
            Row::Line(at) if tape.reads_as(at, text) => Done::Nothing,
            Row::Line(at) => {
                tape.edit(at, text)?;
                Done::Written
            }
            Row::Blank(_) if text.trim().is_empty() => Done::Nothing,
            Row::Blank(at) => {
                tape.insert(at.min(tape.len()), text)?;
                Done::Written
            }
        };
        self.opened = None;
        Ok(done)
    }

    /// Commit `row` and say where the caret goes for `step`. Refused, nothing changed and the
    /// caret stays.
    pub fn step(&mut self, tape: &mut Tape, row: Row, text: &str, step: Step) -> Result<Row> {
        let done = if step == Step::Erase {
            match row {
                Row::Line(at) => {
                    tape.delete(at)?;
                    Done::Deleted
                }
                Row::Blank(_) => Done::Nothing,
            }
        } else {
            self.commit(tape, row, text)?
        };
        self.opened = None;
        let len = tape.len();
        let end = Row::Blank(len);
        // The line the row is, or has become; and the first line below it.
        let (this, below) = match (row, done) {
            (Row::Line(at), Done::Deleted) => (None, at),
            (Row::Line(at), _) | (Row::Blank(at), Done::Written) => (Some(at), at + 1),
            (Row::Blank(at), _) => (None, at),
        };
        let line_or_end = |at: usize| if at < len { Row::Line(at) } else { end };
        let above = match (row, this) {
            (_, Some(at)) | (Row::Line(at) | Row::Blank(at), None) => at.checked_sub(1),
        };
        Ok(match step {
            // In a blank row with nothing in it, that is the row itself.
            Step::Enter => {
                self.opened = Some(below);
                Row::Blank(below)
            }
            Step::Down => line_or_end(below),
            Step::Up | Step::Erase => match above {
                Some(at) => Row::Line(at),
                None => this.map_or_else(|| line_or_end(0), Row::Line),
            },
        })
    }
}

/// A key a [`TapeEditor`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    Up,
    Down,
    Tab,
    Escape,
    Backspace,
}

/// A tape with a notebook's caret: the row being typed in, what it holds and where its caret is,
/// and the offers for the word at the caret. A client with one edit control moves that control to
/// [`TapeEditor::row`] and copies [`TapeEditor::text`] into it after every call.
#[derive(Clone, Debug)]
pub struct TapeEditor {
    tape: Tape,
    book: Notebook,
    assist: Assist,
    row: Row,
    text: String,
    /// A byte offset into `text`.
    caret: usize,
    note: String,
}

impl TapeEditor {
    /// The caret in the blank row at the end.
    #[must_use]
    pub fn new(tape: Tape) -> Self {
        let row = Row::Blank(tape.len());
        let mut editor = Self {
            tape,
            book: Notebook::default(),
            assist: Assist::default(),
            row,
            text: String::new(),
            caret: 0,
            note: String::new(),
        };
        editor.say_circles();
        editor
    }

    #[must_use]
    pub fn tape(&self) -> &Tape {
        &self.tape
    }

    #[must_use]
    pub fn into_tape(self) -> Tape {
        self.tape
    }

    #[must_use]
    pub fn rows(&self) -> Vec<Row> {
        self.book.rows(&self.tape)
    }

    #[must_use]
    pub fn row(&self) -> Row {
        self.row
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// A byte offset into [`TapeEditor::text`].
    #[must_use]
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// A row that does not read, or the circle the tape is in; empty when there is nothing to say.
    #[must_use]
    pub fn note(&self) -> &str {
        &self.note
    }

    /// What the band under the rows shows: the offers, or the call the caret is in.
    #[must_use]
    pub fn band(&self) -> Vec<Piece> {
        assist::band(&self.assist, true)
    }

    #[must_use]
    pub fn is_offering(&self) -> bool {
        self.assist.is_offering()
    }

    /// `row`'s text as it is coloured: what is being typed for the caret's row, the line's own
    /// text for any other.
    #[must_use]
    pub fn shown(&self, row: Row) -> (String, Vec<TapeSpan>) {
        if row == self.row {
            let spans = self.tape.spans(&self.text, Some(self.caret));
            return (self.text.clone(), spans);
        }
        let text = Notebook::text(row, &self.tape);
        let spans = self.tape.spans(&text, None);
        (text, spans)
    }

    /// The edit control's text or caret changed.
    pub fn typed(&mut self, text: &str, caret: usize) {
        text.clone_into(&mut self.text);
        self.caret = text.floor_char_boundary(caret);
        self.tape.assist(&mut self.assist, &self.text, self.caret);
    }

    /// Answer `key`; `false` leaves it to the control (Backspace in a row with text, Tab with
    /// nothing offered, Escape with nothing to take back).
    pub fn key(&mut self, key: Key) -> bool {
        let offering = self.assist.is_offering();
        match key {
            Key::Tab if offering => {
                if let Some((span, insert)) = self.assist.accept() {
                    self.text.replace_range(span.clone(), &insert);
                    self.caret = span.start + insert.len();
                    self.tape.assist(&mut self.assist, &self.text, self.caret);
                }
            }
            Key::Down if offering => self.assist.step(1),
            Key::Up if offering => self.assist.step(-1),
            Key::Escape if offering => self.assist.dismiss(),
            Key::Escape if self.text != Notebook::text(self.row, &self.tape) => {
                self.go(self.row);
            }
            Key::Enter => self.step(Step::Enter),
            Key::Down => self.step(Step::Down),
            Key::Up => self.step(Step::Up),
            Key::Backspace if self.text.is_empty() => self.step(Step::Erase),
            Key::Tab | Key::Escape | Key::Backspace => return false,
        }
        true
    }

    /// A click on `row`: the row the caret leaves is written first, and stays when it does not
    /// read.
    pub fn click(&mut self, row: Row) {
        if row == self.row {
            return;
        }
        let done = match self.book.commit(&mut self.tape, self.row, &self.text) {
            Ok(done) => done,
            Err(error) => {
                self.note = error.to_string();
                return;
            }
        };
        // The lines under the click moved by the one written or deleted; a blank row other than
        // the caret's is the one at the end.
        let row = match (self.row, done, row) {
            (Row::Blank(at), Done::Written, Row::Line(n)) if (at..).contains(&n) => {
                Row::Line(n + 1)
            }
            (Row::Line(at), Done::Deleted, Row::Line(n)) if (at..).contains(&n) => Row::Line(n - 1),
            _ => row,
        };
        let end = Row::Blank(self.tape.len());
        self.landed(self.rows().into_iter().find(|r| *r == row).unwrap_or(end));
    }

    pub fn undo(&mut self) {
        if self.tape.undo() {
            self.reset();
        }
    }

    /// A saved tape over this one ([`Tape::replace`]), the caret in the blank row at its end, and
    /// the note saying so — or why the file is not one, the tape untouched. `true` when it opened.
    pub fn open_file(&mut self, path: &std::path::Path) -> bool {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        self.opened(&name, Tape::open_file(path))
    }

    /// [`TapeEditor::open_file`] from bytes, `name` only for the note.
    pub fn open_bytes(&mut self, name: &str, bytes: &[u8]) -> bool {
        self.opened(name, Tape::open_bytes(bytes))
    }

    fn opened(&mut self, name: &str, read: crate::Result<Tape>) -> bool {
        match read {
            Ok(opened) => {
                self.tape.replace(opened);
                self.book = Notebook::default();
                self.landed(Row::Blank(self.tape.len()));
                if self.note.is_empty() {
                    self.note = tr!(
                        "Opened {name}; Undo brings back the lines it replaced",
                        name = name
                    );
                }
                true
            }
            Err(error) => {
                self.note = format!("{name}: {error}");
                false
            }
        }
    }

    pub fn redo(&mut self) {
        if self.tape.redo() {
            self.reset();
        }
    }

    /// The line the caret was on, or the end, after the tape changed under it.
    fn reset(&mut self) {
        self.book = Notebook::default();
        let row = match self.row {
            Row::Line(at) if at < self.tape.len() => Row::Line(at),
            _ => Row::Blank(self.tape.len()),
        };
        self.landed(row);
    }

    fn step(&mut self, step: Step) {
        match self.book.step(&mut self.tape, self.row, &self.text, step) {
            Ok(row) => self.landed(row),
            Err(error) => self.note = error.to_string(),
        }
    }

    /// Put the caret at the end of `row`, holding its own text.
    fn go(&mut self, row: Row) {
        self.row = row;
        self.text = Notebook::text(row, &self.tape);
        self.caret = self.text.len();
        self.assist.clear();
    }

    fn landed(&mut self, row: Row) {
        self.go(row);
        self.say_circles();
    }

    fn say_circles(&mut self) {
        self.note = self.tape.circles().map_or_else(String::new, |circles| {
            tr!(
                "{circles}: #NUM! until the circle is broken",
                circles = circles
            )
        });
    }
}

/// What [`Notebook::commit`] did to the tape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Nothing,
    Written,
    Deleted,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tape(lines: &[&str]) -> Tape {
        let mut t = Tape::default();
        for l in lines {
            t.push(l).unwrap();
        }
        t
    }

    fn texts(t: &Tape) -> Vec<String> {
        t.lines().into_iter().map(|l| l.text).collect()
    }

    /// A saved tape opened in an editor: its lines, the caret at the end, the note saying so;
    /// Undo brings back the lines before. A spreadsheet that is not one leaves them be.
    #[test]
    fn an_editor_opens_a_saved_tape_and_undo_takes_it_back() {
        let saved = tape(&["a = 2", "a * 21"]);
        let app = crate::App::new();
        app.open_document(saved.promote().unwrap()).unwrap();
        let bytes = app.save_bytes(grind_core::Form::Flat).unwrap();

        let mut editor = TapeEditor::new(tape(&["1 + 1"]));
        assert!(editor.open_bytes("answer.fods", &bytes));
        assert_eq!(texts(editor.tape()), ["a = 2", "a*21"]);
        assert_eq!(editor.row(), Row::Blank(2));
        assert!(editor.note().starts_with("Opened answer.fods"));
        editor.undo();
        assert_eq!(texts(editor.tape()), ["1+1"]);

        assert!(!editor.open_bytes("other.fods", b"not a spreadsheet"));
        assert!(
            editor.note().starts_with("other.fods: "),
            "{}",
            editor.note()
        );
        assert_eq!(texts(editor.tape()), ["1+1"]);
    }

    #[test]
    fn enter_on_the_last_row_adds_a_line_and_moves_to_a_new_blank_row() {
        let mut t = Tape::default();
        let mut book = Notebook::default();
        assert_eq!(book.rows(&t), [Row::Blank(0)]);
        let at = book
            .step(&mut t, Row::Blank(0), "1 + 1", Step::Enter)
            .unwrap();
        assert_eq!(at, Row::Blank(1));
        let at = book.step(&mut t, at, "#1 * 3", Step::Enter).unwrap();
        assert_eq!(at, Row::Blank(2));
        assert_eq!(texts(&t), ["1+1", "#1*3"]);
        assert_eq!(book.rows(&t), [Row::Line(0), Row::Line(1), Row::Blank(2)]);
        // Enter in the empty row has nothing to do.
        assert_eq!(
            book.step(&mut t, at, " ", Step::Enter).unwrap(),
            Row::Blank(2)
        );
        assert_eq!(t.len(), 2);
    }

    #[test]
    fn enter_on_a_line_opens_a_row_under_it_that_becomes_a_line() {
        let mut t = tape(&["1", "2"]);
        let mut book = Notebook::default();
        let at = book.step(&mut t, Row::Line(0), "1", Step::Enter).unwrap();
        assert_eq!(at, Row::Blank(1));
        assert_eq!(
            book.rows(&t),
            [Row::Line(0), Row::Blank(1), Row::Line(1), Row::Blank(2)]
        );
        assert_eq!(Notebook::label(Row::Blank(1), &t), "+");
        assert_eq!(Notebook::label(Row::Blank(2), &t), "#3");
        let at = book.step(&mut t, at, "1.5", Step::Enter).unwrap();
        assert_eq!(texts(&t), ["1", "1.5", "2"]);
        assert_eq!(at, Row::Blank(2), "and opens the next one under it");
        // Leaving an opened row empty closes it.
        let at = book.step(&mut t, at, "", Step::Down).unwrap();
        assert_eq!(at, Row::Line(2));
        assert_eq!(book.rows(&t).len(), 4);
    }

    #[test]
    fn the_arrows_commit_the_row_and_move_to_the_next() {
        let mut t = tape(&["a = 1", "a + 1"]);
        let mut book = Notebook::default();
        let at = book
            .step(&mut t, Row::Line(0), "a = 5", Step::Down)
            .unwrap();
        assert_eq!(at, Row::Line(1));
        assert_eq!(t.lines()[1].value, "6");
        assert_eq!(
            book.step(&mut t, at, "a + 1", Step::Down).unwrap(),
            Row::Blank(2)
        );
        assert_eq!(
            book.step(&mut t, Row::Blank(2), "", Step::Up).unwrap(),
            Row::Line(1)
        );
        assert_eq!(
            book.step(&mut t, Row::Line(0), "a = 5", Step::Up).unwrap(),
            Row::Line(0)
        );
        // An unchanged line is not written again, so there is nothing more to undo.
        t.undo();
        assert_eq!(t.lines()[0].text, "a = 1");
    }

    #[test]
    fn a_refused_row_stays_with_the_caret_in_it() {
        let mut t = tape(&["1"]);
        let mut book = Notebook::default();
        assert!(book.step(&mut t, Row::Line(0), "1 +", Step::Down).is_err());
        assert!(
            book.step(&mut t, Row::Blank(1), "2 *", Step::Enter)
                .is_err()
        );
        assert_eq!(texts(&t), ["1"]);
    }

    #[test]
    fn erasing_an_empty_row_deletes_its_line_and_goes_up() {
        let mut t = tape(&["1", "2", "3"]);
        let mut book = Notebook::default();
        assert_eq!(
            book.step(&mut t, Row::Line(1), "", Step::Erase).unwrap(),
            Row::Line(0)
        );
        assert_eq!(texts(&t), ["1", "3"]);
        assert_eq!(
            book.step(&mut t, Row::Line(0), "", Step::Erase).unwrap(),
            Row::Line(0)
        );
        assert_eq!(texts(&t), ["3"]);
        assert_eq!(
            book.step(&mut t, Row::Blank(1), "", Step::Erase).unwrap(),
            Row::Line(0)
        );
        assert_eq!(
            book.step(&mut t, Row::Line(0), "", Step::Erase).unwrap(),
            Row::Blank(0)
        );
        assert!(t.is_empty());
    }

    #[test]
    fn the_editor_types_lines_completes_names_and_moves_with_the_keys() {
        let mut ed = TapeEditor::new(Tape::default());
        ed.typed("foo = 3", 7);
        assert!(ed.key(Key::Enter));
        assert_eq!((ed.row(), ed.text()), (Row::Blank(1), ""));
        ed.typed("2 * fo", 6);
        assert!(ed.is_offering());
        let band: String = ed.band().iter().map(|p| p.text.as_str()).collect();
        assert!(band.starts_with("foo"), "{band}");
        assert!(ed.key(Key::Tab));
        assert_eq!((ed.text(), ed.caret()), ("2 * foo", 7));
        let (_, spans) = ed.shown(ed.row());
        assert!(spans.iter().any(|s| s.ink == crate::TapeInk::Name));
        assert!(ed.key(Key::Enter));
        assert_eq!(ed.tape().lines()[1].value, "6");
        // A line that does not read keeps the caret, and the editor says why.
        ed.typed("1 +", 3);
        assert!(ed.key(Key::Enter));
        assert_eq!((ed.row(), ed.text()), (Row::Blank(2), "1 +"));
        assert_ne!(ed.note(), "");
        // Escape takes the row back to what it was; Backspace in it, emptied, goes up.
        assert!(ed.key(Key::Escape));
        assert_eq!(ed.text(), "");
        assert!(
            !ed.key(Key::Escape),
            "nothing left to take back: the dialog's"
        );
        assert!(ed.key(Key::Backspace));
        assert_eq!((ed.row(), ed.text()), (Row::Line(1), "2*foo"));
        ed.typed("2*fo", 4);
        assert!(!ed.key(Key::Backspace), "a row with text is the control's");
        assert!(ed.key(Key::Tab), "the offer for the word at the caret");
        assert_eq!(ed.text(), "2*foo");
    }

    #[test]
    fn a_click_writes_the_row_left_and_undo_keeps_the_caret_near() {
        let mut ed = TapeEditor::new(tape(&["1", "2"]));
        ed.typed("3", 1);
        ed.click(Row::Line(0));
        assert_eq!(texts(ed.tape()), ["1", "2", "3"]);
        assert_eq!((ed.row(), ed.text()), (Row::Line(0), "1"));
        ed.typed("1 +", 3);
        ed.click(Row::Line(1));
        assert_eq!(
            ed.row(),
            Row::Line(0),
            "a row that does not read is not left"
        );
        ed.typed("10", 2);
        ed.click(Row::Line(1));
        ed.undo();
        assert_eq!(texts(ed.tape()), ["1", "2", "3"]);
        assert_eq!((ed.row(), ed.text()), (Row::Line(1), "2"));
        ed.redo();
        assert_eq!(ed.tape().lines()[0].value, "10");
        // A line emptied and left goes, and the click lands on the line it meant.
        ed.typed("", 0);
        ed.click(Row::Line(2));
        assert_eq!((ed.row(), ed.text()), (Row::Line(1), "3"));
    }

    /// A key the editor has nothing for is the control's, and the arrows walk the offers while
    /// there are any.
    #[test]
    fn the_keys_answer_the_offers_first() {
        let mut ed = TapeEditor::new(tape(&["foo = 3", "fob = 4"]));
        assert!(!ed.is_offering());
        assert!(!ed.key(Key::Tab), "nothing to take");
        let accepted = |keys: &[Key]| {
            let mut ed = ed.clone();
            ed.typed("2*fo", 4);
            for key in keys {
                assert!(ed.key(*key));
            }
            assert_eq!(ed.row(), Row::Blank(2), "the caret stays");
            ed.key(Key::Tab);
            ed.text().to_owned()
        };
        let first = accepted(&[]);
        let second = accepted(&[Key::Down]);
        assert_eq!(accepted(&[Key::Down, Key::Up]), first);
        let mut both = [first.as_str(), second.as_str()];
        both.sort_unstable();
        assert_eq!(both, ["2*fob", "2*foo"]);
        // Escape puts the offers away and leaves the text.
        assert_eq!(accepted(&[Key::Escape]), "2*fo");
        // With none, the arrows leave the row.
        ed.typed("1", 1);
        assert!(!ed.is_offering());
        assert!(ed.key(Key::Up));
        assert_eq!(ed.row(), Row::Line(1));
        assert!(ed.key(Key::Down));
        assert_eq!(ed.row(), Row::Line(2));
        assert_eq!(texts(&ed.into_tape()), ["foo = 3", "fob = 4", "1"]);
    }

    /// Leaving a row that adds or takes a line moves the ones under it, and the caret still lands
    /// on the row that was clicked.
    #[test]
    fn a_click_lands_on_the_line_it_meant() {
        let clicked = |at: usize, text: &str, row: Row| {
            let mut ed = TapeEditor::new(tape(&["1", "2", "3"]));
            ed.click(Row::Line(at));
            // Opens a blank row under it when the text goes into one.
            if !text.is_empty() {
                ed.key(Key::Enter);
            }
            ed.typed(text, text.len());
            ed.click(row);
            (ed.row(), ed.text().to_owned())
        };
        let line = |n: usize, text: &str| (Row::Line(n), text.to_owned());
        // `9` becomes line 1, between `1` and `2`.
        assert_eq!(clicked(0, "9", Row::Line(0)), line(0, "1"));
        assert_eq!(clicked(0, "9", Row::Line(1)), line(2, "2"));
        assert_eq!(clicked(0, "9", Row::Line(2)), line(3, "3"));
        assert_eq!(
            clicked(0, "9", Row::Blank(3)),
            (Row::Blank(4), String::new())
        );
        // `2` goes.
        assert_eq!(clicked(1, "", Row::Line(0)), line(0, "1"));
        assert_eq!(clicked(1, "", Row::Line(2)), line(1, "3"));
        assert_eq!(
            clicked(1, "", Row::Blank(3)),
            (Row::Blank(2), String::new())
        );
    }

    /// Undoing the line the caret is on puts the caret in the blank row at the end.
    #[test]
    fn undoing_the_last_line_leaves_the_caret_at_the_end() {
        let mut ed = TapeEditor::new(tape(&["1"]));
        ed.typed("2", 1);
        ed.click(Row::Line(0));
        ed.click(Row::Line(1));
        assert_eq!(ed.text(), "2");
        ed.undo();
        assert_eq!(texts(ed.tape()), ["1"]);
        assert_eq!((ed.row(), ed.text()), (Row::Blank(1), ""));
    }

    #[test]
    fn a_tape_in_a_circle_says_so() {
        let mut ed = TapeEditor::new(tape(&["a = 1", "b = a + 1"]));
        assert_eq!(ed.note(), "");
        ed.click(Row::Line(0));
        ed.typed("a = b", 5);
        ed.key(Key::Enter);
        assert!(
            ed.note().ends_with("until the circle is broken"),
            "{}",
            ed.note()
        );
        ed.undo();
        assert_eq!(ed.note(), "");
    }

    #[test]
    fn a_tape_is_opened_from_its_file() {
        let path = std::env::temp_dir().join(format!("grind-tape-{}.fods", std::process::id()));
        let app = crate::App::new();
        app.open_document(tape(&["6 * 7"]).promote().unwrap())
            .unwrap();
        app.save_file(&path, grind_core::Form::Flat).unwrap();
        let mut ed = TapeEditor::new(Tape::default());
        assert!(ed.open_file(&path));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(texts(ed.tape()), ["6*7"]);
        assert!(!ed.open_file(&path), "it is gone");
        assert_eq!(texts(ed.tape()), ["6*7"]);
    }

    #[test]
    fn a_line_emptied_and_left_is_deleted() {
        let mut t = tape(&["1", "2"]);
        let mut book = Notebook::default();
        assert_eq!(
            book.commit(&mut t, Row::Line(0), " ").unwrap(),
            Done::Deleted
        );
        assert_eq!(texts(&t), ["2"]);
        assert_eq!(
            book.commit(&mut t, Row::Blank(1), "").unwrap(),
            Done::Nothing
        );
    }
}
