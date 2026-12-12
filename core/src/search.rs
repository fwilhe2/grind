// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Ranking a list of short labels against something a person is typing — the command palettes in
//! the browser and the GNOME window share it, so a query ranks the same in both — and what a
//! palette ran lately, which it offers first.

/// How well `needle` matches `haystack`, and where: a case-insensitive subsequence match that
/// scores a letter starting a word above one inside a word, and adjacent letters above scattered
/// ones. Positions are in `char`s. `None` when a letter of the needle is missing. Deliberately
/// stable, so the first row does not jump as more is typed.
pub fn score(haystack: &str, needle: &str) -> Option<(i32, Vec<usize>)> {
    let hay: Vec<char> = haystack.chars().flat_map(char::to_lowercase).collect();
    // Word starts, computed once: the beginning, and any letter after a space or a hyphen.
    let boundary = |at: usize| at == 0 || matches!(hay.get(at - 1), Some(' ' | '-' | ':' | '('));

    let mut score = 0;
    let mut hits = Vec::new();
    let mut at = 0;
    let mut previous: Option<usize> = None;
    for want in needle.chars().flat_map(char::to_lowercase) {
        if want == ' ' {
            continue;
        }
        let found = hay[at..].iter().position(|c| *c == want)? + at;
        score += match () {
            // `checked_sub`, because the first character of the haystack is position zero and
            // `found - 1` there is not a position at all.
            () if found.checked_sub(1) == previous && previous.is_some() => 6,
            () if boundary(found) => 5,
            () => 1,
        };
        hits.push(found);
        previous = Some(found);
        at = found + 1;
    }
    // A short title that matched is a better answer than a long one that also did: "Bold"
    // should beat "Bold the selection's borders" for `bol`.
    score = score * 100 - hay.len() as i32;
    Some((score, hits))
}

/// The commands a palette ran lately, by id, newest first: what it offers before anything is
/// typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lately(Vec<String>);

impl Lately {
    /// How many are kept; the oldest falls off.
    pub const KEPT: usize = 5;

    /// Read from [`Lately::write`]'s text: one id a line.
    #[must_use]
    pub fn read(text: &str) -> Lately {
        let mut lately = Lately::default();
        for id in text.lines().rev().filter(|id| !id.trim().is_empty()) {
            lately.ran(id.trim());
        }
        lately
    }

    #[must_use]
    pub fn write(&self) -> String {
        self.0.iter().flat_map(|id| [id.as_str(), "\n"]).collect()
    }

    /// The ids, newest first.
    #[must_use]
    pub fn ids(&self) -> &[String] {
        &self.0
    }

    /// `id` was run: it moves to the front.
    pub fn ran(&mut self, id: &str) {
        self.0.retain(|kept| kept != id);
        self.0.insert(0, id.to_owned());
        self.0.truncate(Self::KEPT);
    }

    /// `rows` with the ones run lately first, newest first, and the rest in their own order.
    #[must_use]
    pub fn first<T>(&self, rows: Vec<T>, id: impl Fn(&T) -> &str) -> Vec<T> {
        let mut keyed: Vec<(usize, T)> = rows
            .into_iter()
            .map(|row| {
                let rank = self
                    .0
                    .iter()
                    .position(|kept| kept == id(&row))
                    .unwrap_or(Self::KEPT);
                (rank, row)
            })
            .collect();
        keyed.sort_by_key(|(rank, _)| *rank);
        keyed.into_iter().map(|(_, row)| row).collect()
    }

    /// What the palette of the program called `program` ran lately, as it was last remembered.
    #[must_use]
    pub fn recall(program: &str) -> Lately {
        crate::window::state(|name| std::env::var_os(name), &Self::file(program))
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map_or_else(Lately::default, |text| Lately::read(&text))
    }

    /// Remember it for the next time `program`'s palette opens.
    ///
    /// # Errors
    /// When there is nowhere to keep it, or it cannot be written.
    pub fn remember(&self, program: &str) -> std::io::Result<()> {
        let path = crate::window::state(|name| std::env::var_os(name), &Self::file(program))
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::NotFound, "no state directory")
            })?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::atomic::write(&path, self.write())
    }

    fn file(program: &str) -> String {
        format!("palette-{program}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_ran_lately_comes_first_newest_first_and_the_rest_keep_their_order() {
        let mut lately = Lately::default();
        lately.ran("bold");
        lately.ran("recalc");
        lately.ran("bold");
        let rows = vec!["open", "save", "recalc", "bold", "sort"];
        assert_eq!(
            lately.first(rows, |row| row),
            ["bold", "recalc", "open", "save", "sort"]
        );
        assert_eq!(Lately::read(&lately.write()), lately);
        for n in 0..10 {
            lately.ran(&n.to_string());
        }
        assert_eq!(lately.write().lines().count(), Lately::KEPT);
        assert_eq!(lately.write().lines().next(), Some("9"));
    }

    #[test]
    fn a_letter_at_the_start_of_a_word_beats_one_in_the_middle() {
        let (start, _) = score("Align left", "al").unwrap();
        let (middle, _) = score("Recalculate", "al").unwrap();
        assert!(start > middle, "{start} vs {middle}");
    }

    /// Adjacent letters outrank a scattering, which is what makes a typed prefix win.
    #[test]
    fn a_run_beats_a_scattering() {
        let (run, _) = score("Recalculate", "rec").unwrap();
        let (scattered, _) = score("Remove borders and clear", "rec").unwrap();
        assert!(run > scattered, "{run} vs {scattered}");
    }

    #[test]
    fn a_letter_that_is_not_there_matches_nothing() {
        assert_eq!(score("Bold", "bz"), None);
    }

    #[test]
    fn the_matched_letters_come_back_so_they_can_be_shown() {
        let (_, hits) = score("Align left", "alle").unwrap();
        assert_eq!(hits, vec![0, 1, 6, 7]);
    }

    /// Positions are `char`s, not bytes, because a palette slices its title by `char`s.
    #[test]
    fn positions_count_characters_rather_than_bytes() {
        let (_, hits) = score("Größe ändern", "än").unwrap();
        assert_eq!(hits, vec![6, 7]);
    }

    /// An empty needle matches everything identically, so a palette must not use it to order rows.
    #[test]
    fn an_empty_needle_says_nothing_about_order() {
        let (a, hits) = score("Bold", "").unwrap();
        let (b, _) = score("Bold", "").unwrap();
        assert_eq!(a, b);
        assert!(hits.is_empty(), "{hits:?}");
    }
}
