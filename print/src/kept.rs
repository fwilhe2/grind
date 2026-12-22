// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! How much is kept between one setting or drawing and the next, so that a long document cannot
//! fill the memory.

/// How many bytes are held.
#[derive(Default)]
pub(crate) struct Held(usize);

impl Held {
    /// Count what was `made` as well: whether everything held so far is over `most` bytes, to be
    /// dropped first.
    // ponytail: everything goes and is made again as it is asked for, a stall of one layout or
    // one drawing on a document of several million characters. Drop the least recently used when
    // one is edited at that size.
    pub(crate) fn add(&mut self, made: usize, most: usize) -> bool {
        /// What an entry costs besides its bytes.
        const ENTRY: usize = 32;
        let over = self.0 > most;
        if over {
            self.0 = 0;
        }
        self.0 += made + ENTRY;
        over
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.0
    }

    #[cfg(test)]
    pub(crate) fn of(bytes: usize) -> Self {
        Held(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is held is dropped once it is over the limit, and only what came after it counts.
    #[test]
    fn what_is_kept_is_dropped_when_it_is_too_much() {
        let mut held = Held::default();
        assert!(!held.add(100, 164));
        assert_eq!(held.0, 132);
        assert!(!held.add(0, 164));
        assert_eq!(held.0, 164);
        assert!(!held.add(1, 164), "all of it is no more than the limit");
        assert!(held.add(8, 164));
        assert_eq!(held.0, 40);
    }
}
