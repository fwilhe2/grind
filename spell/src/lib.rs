// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The spelling dictionaries (`doc/spelling.md`): Hunspell's, compiled in, checked by
//! [`spellbook`], and handed to either application's `App` as a [`Lexicon`] through
//! [`grind_core::spell::Spelled`] — this crate names neither application. `grind-text` decides
//! what a word is and which are checked; this crate answers whether one is spelled right. Separate
//! so two megabytes of word lists go only into binaries that check spelling.
//!
//! **Every language, unless somebody asks for one.** A word is right when any dictionary knows it,
//! so a German letter quoting English underlines neither. The document's own language —
//! [`choose`]: the one named, else the one the document states, else the one knowing most of its
//! words — is asked first and gives suggestions; naming one ([`Setting::In`]) checks in it alone.
//! The person's own word list ([`personal`]) is theirs, never written into a document.

#![warn(unreachable_pub)]

use grind_core::tr;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

use grind_core::spell::{GUESS_SAMPLE, Lexicon, Spelled, normalise};

/// A language this build has a dictionary for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    /// American English — SCOWL's `en_US`, size 60, the Hunspell project's own.
    English,
    /// German, reformed spelling — igerman98's `de_DE`.
    German,
    /// French — Grammalecte's, the reformed spelling of 1990 and its older variants both.
    French,
    /// Spanish — RLA-ES's `es_ES`, the Spanish of Spain.
    Spanish,
    /// Italian — the Italian Writing Aids' `it_IT`.
    Italian,
    /// European Portuguese — the University of Minho's `pt_PT`, in the 1990 agreement's spelling.
    Portuguese,
    /// Polish — the Polish Native Lang Project's `pl_PL`.
    Polish,
}

impl Language {
    /// Every language this build carries, in the order a guess prefers on a tie.
    pub const ALL: [Language; 7] = [
        Language::English,
        Language::German,
        Language::French,
        Language::Spanish,
        Language::Italian,
        Language::Portuguese,
        Language::Polish,
    ];

    /// The BCP 47 tag of the dictionary itself.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            Language::English => "en-US",
            Language::German => "de-DE",
            Language::French => "fr-FR",
            Language::Spanish => "es-ES",
            Language::Italian => "it-IT",
            Language::Portuguese => "pt-PT",
            Language::Polish => "pl-PL",
        }
    }

    /// Its name, in itself — what a picker shows, since somebody looking for German looks for
    /// *Deutsch*.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English (US)",
            Language::German => "Deutsch",
            Language::French => "Français",
            Language::Spanish => "Español",
            Language::Italian => "Italiano",
            Language::Portuguese => "Português",
            Language::Polish => "Polski",
        }
    }

    /// The language in two capitals — `DE` — for a status bar.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "EN",
            Language::German => "DE",
            Language::French => "FR",
            Language::Spanish => "ES",
            Language::Italian => "IT",
            Language::Portuguese => "PT",
            Language::Polish => "PL",
        }
    }

    /// The dictionary for a BCP 47 tag or a POSIX locale name — `de`, `de-AT`, `de_DE.UTF-8`,
    /// `en-GB`. Matched on the language alone, since there is one dictionary per language: `en-GB`
    /// is checked as American English and `pt-BR` as European Portuguese, and each says so
    /// (`doc/spelling.md`, "Regional spellings").
    #[must_use]
    pub fn from_tag(tag: &str) -> Option<Language> {
        let language = tag
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match language.as_str() {
            "en" => Some(Language::English),
            "de" => Some(Language::German),
            "fr" => Some(Language::French),
            "es" => Some(Language::Spanish),
            "it" => Some(Language::Italian),
            "pt" => Some(Language::Portuguese),
            "pl" => Some(Language::Polish),
            _ => None,
        }
    }

    #[cfg(feature = "bundled")]
    fn files(self) -> (&'static str, &'static str) {
        macro_rules! pair {
            ($tag:literal) => {
                (
                    include_str!(concat!("../dictionaries/", $tag, ".aff")),
                    include_str!(concat!("../dictionaries/", $tag, ".dic")),
                )
            };
        }
        match self {
            Language::English => pair!("en-US"),
            Language::German => pair!("de-DE"),
            Language::French => pair!("fr-FR"),
            Language::Spanish => pair!("es-ES"),
            Language::Italian => pair!("it-IT"),
            Language::Portuguese => pair!("pt-PT"),
            Language::Polish => pair!("pl-PL"),
        }
    }

    fn cell(self) -> &'static OnceLock<spellbook::Dictionary> {
        static CELLS: [OnceLock<spellbook::Dictionary>; Language::ALL.len()] =
            [const { OnceLock::new() }; Language::ALL.len()];
        &CELLS[self as usize]
    }

    /// Whether this language's dictionary is here: always, in a build that carries them, and
    /// once [`Language::provide`] has been handed it in one that does not.
    #[must_use]
    pub fn available(self) -> bool {
        cfg!(feature = "bundled") || self.cell().get().is_some()
    }

    /// Hand over the Hunspell files of a dictionary this build does not carry — what the
    /// browser fetches the first time a language is asked for. The first call for a language
    /// wins; the files are parsed here, which is 40 to 300 milliseconds.
    pub fn provide(self, aff: &str, dic: &str) -> Result<(), String> {
        if self.cell().get().is_some() {
            return Ok(());
        }
        let parsed = spellbook::Dictionary::new(aff, dic)
            .map_err(|e| format!("the {} dictionary does not parse: {e}", self.tag()))?;
        let _ = self.cell().set(parsed);
        Ok(())
    }

    /// The parsed dictionary — built the first time it is asked for (40 to 300 milliseconds,
    /// Polish the slowest) and shared for the life of the process. In a build without the
    /// bundled dictionaries it is the one [`Language::provide`] was given, and asking for a
    /// language that was never provided is a bug in the caller: ask [`Language::available`].
    #[must_use]
    pub fn dictionary(self) -> &'static spellbook::Dictionary {
        self.cell().get_or_init(|| {
            #[cfg(feature = "bundled")]
            {
                let (aff, dic) = self.files();
                spellbook::Dictionary::new(aff, dic)
                    .unwrap_or_else(|e| panic!("the bundled {} dictionary parses: {e}", self.tag()))
            }
            #[cfg(not(feature = "bundled"))]
            panic!("the {} dictionary was never provided", self.tag())
        })
    }
}

/// A [`Lexicon`]: one language's dictionary — or that one first and every other after it — and
/// the words somebody has said are right.
pub struct Speller {
    language: Language,
    /// Whether a word any other dictionary knows is right too ([`Speller::every`]).
    every: bool,
    /// The personal list and whatever was added this session — "Add to Dictionary" and
    /// "Ignore" both land here; only the first also writes [`personal`]'s file.
    words: RwLock<BTreeSet<String>>,
    /// The dictionaries' answer for each word asked, kept: a window asks again about every word
    /// in view at each paint, and a name no dictionary knows costs one check per language. Kept
    /// with how many dictionaries had arrived, and dropped when another does.
    answers: RwLock<(usize, HashMap<String, bool>)>,
}

impl Speller {
    /// A speller for `language` alone.
    #[must_use]
    pub fn new(language: Language, words: BTreeSet<String>) -> Self {
        Speller {
            language,
            every: false,
            words: RwLock::new(words),
            answers: RwLock::default(),
        }
    }

    /// A speller that asks `first` and then every other language this build has — what a document
    /// is checked with unless somebody named one. Suggestions, and the language messages name,
    /// are `first`'s. Where dictionaries are fetched rather than carried, "every other" is the
    /// ones that have arrived.
    #[must_use]
    pub fn every(first: Language, words: BTreeSet<String>) -> Self {
        Speller {
            every: true,
            ..Speller::new(first, words)
        }
    }

    /// Accept `word` from now on, for as long as this speller lives.
    pub fn accept(&self, word: &str) {
        self.words.write().unwrap().insert(normalise(word));
    }

    /// Stop accepting `word` — what removing it from the personal list means for a document
    /// already open. A word the dictionary itself knows stays known, of course.
    pub fn forget(&self, word: &str) {
        self.words.write().unwrap().remove(&normalise(word));
    }
}

impl Lexicon for Speller {
    fn knows(&self, word: &str) -> bool {
        {
            let words = self.words.read().unwrap();
            // A listed word is accepted as listed and capitalised, the way Hunspell treats its
            // own: `grind` listed means `Grind` at the start of a sentence is right too.
            if words.contains(word) || words.contains(&lower_first(word)) {
                return true;
            }
        }
        let arrived = Language::ALL.iter().filter(|l| l.available()).count();
        {
            let answers = self.answers.read().unwrap();
            if answers.0 == arrived
                && let Some(&known) = answers.1.get(word)
            {
                return known;
            }
        }
        // The others are asked only about a word the first dictionary does not know, so they
        // cost nothing for a word spelled right in the document's own language.
        let known = self.language.dictionary().check(word)
            || self.every
                && Language::ALL
                    .iter()
                    .filter(|other| **other != self.language && other.available())
                    .any(|other| other.dictionary().check(word));
        let mut answers = self.answers.write().unwrap();
        if answers.0 != arrived || answers.1.len() >= ANSWERS_KEPT {
            *answers = (arrived, HashMap::new());
        }
        answers.1.insert(word.to_owned(), known);
        known
    }

    fn suggest(&self, word: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.language.dictionary().suggest(word, &mut out);
        out
    }

    fn language(&self) -> &str {
        self.language.tag()
    }
}

/// How many words' answers a speller keeps before it starts again.
const ANSWERS_KEPT: usize = 100_000;

fn lower_first(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Why a document is being checked in the language it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Somebody named it: `--language`, or a shell's picker.
    Named,
    /// The document states it (`fo:language` on its `Standard` style).
    Stated,
    /// It states none, and this dictionary knew the most of its words.
    Guessed,
    /// It states none and has no words to judge by — the desktop's language, or English.
    Default,
}

impl Source {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Source::Named => tr!("chosen"),
            Source::Stated => tr!("stated by the document"),
            Source::Guessed => tr!("guessed from the text"),
            Source::Default => tr!("the default"),
        }
    }
}

/// The language a document is checked in, and why.
///
/// Unless it was [`Source::Named`], `language` is only the *first* dictionary asked and the one
/// suggestions come from: a word any other dictionary knows is accepted as well ([`Choice::every`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub language: Language,
    pub source: Source,
}

impl Choice {
    /// Whether every language's words are accepted — anything but a language somebody named.
    #[must_use]
    pub fn every(self) -> bool {
        self.source != Source::Named
    }

    /// What a status bar shows: `All languages`, or the one language's own name.
    #[must_use]
    pub fn name(self) -> &'static str {
        if self.every() {
            Setting::Automatic.label()
        } else {
            self.language.name()
        }
    }

    /// The short form, for a narrow status line: `all`, or the one language's tag.
    #[must_use]
    pub fn tag(self) -> &'static str {
        if self.every() {
            "all"
        } else {
            self.language.tag()
        }
    }

    /// One sentence on what is checked and why — `every language, suggestions in Deutsch (guessed
    /// from the text)`, or `Deutsch (chosen)`.
    #[must_use]
    pub fn describe(self) -> String {
        if self.every() {
            tr!(
                "every language, suggestions in {language} ({source})",
                language = self.language.name(),
                source = self.source.label()
            )
        } else {
            format!("{} ({})", self.language.name(), self.source.label())
        }
    }
}

/// What [`choose`] answers when there is nothing to check in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unchecked {
    /// The document states a language this build has no dictionary for. Checking Dutch in
    /// English would underline every word, so it is not checked at all.
    NoDictionary(String),
    /// The document says it is in no language (`zxx`) — code, a list of part numbers.
    NoLanguage,
    /// This build fetches its dictionaries and this one has not arrived yet: whoever asks
    /// fetches it, [`Language::provide`]s it, and asks again.
    NotLoaded(Language),
}

impl std::fmt::Display for Unchecked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unchecked::NoDictionary(tag) => f.write_str(&tr!(
                "the document is in {tag}, and grind has no dictionary for it",
                tag = tag
            )),
            Unchecked::NoLanguage => f.write_str(tr!("the document says it is in no language")),
            Unchecked::NotLoaded(language) => f.write_str(&tr!(
                "the {language} dictionary has not been loaded yet",
                language = grind_core::said(language.name())
            )),
        }
    }
}

/// Which language to check `app`'s document in: `named` if somebody named one, then the one the
/// document states, then a guess from its words, then the desktop's language, then English.
/// Anything but `named` is the first of every language rather than the only one
/// ([`Choice::every`]).
pub fn choose(app: &(impl Spelled + ?Sized), named: Option<Language>) -> Result<Choice, Unchecked> {
    let choice = |language, source| Ok(Choice { language, source });
    if let Some(language) = named {
        return choice(language, Source::Named);
    }
    if let Some(tag) = app.stated_language() {
        if tag.eq_ignore_ascii_case("zxx") {
            return Err(Unchecked::NoLanguage);
        }
        return match Language::from_tag(&tag) {
            Some(language) => choice(language, Source::Stated),
            None => Err(Unchecked::NoDictionary(tag)),
        };
    }
    let desktop = grind_core::locale::from_desktop().and_then(|l| Language::from_tag(&l.tag()));
    if let Some(language) = guess(app, desktop) {
        return choice(language, Source::Guessed);
    }
    choice(desktop.unwrap_or(Language::English), Source::Default)
}

/// The guess, in two stages so that guessing never costs seven dictionaries.
///
/// First by **common words** ([`Common`]): whichever language's most frequent short words occur
/// most often. It loads nothing, and it tells apart the languages a full dictionary is worst at
/// telling apart — Spanish, Portuguese and Italian share a great many words and very few of
/// their articles and particles. Only a text with not one of them in it (a heading, a list of
/// nouns) falls to the second stage: a vote by the full dictionaries of the desktop's language
/// and English, the two the default would pick between anyway — so at most two are loaded.
fn guess(app: &(impl Spelled + ?Sized), desktop: Option<Language>) -> Option<Language> {
    let sample = app.sample();
    if let Some(&(best, language)) = common_counts_of(&sample).first()
        && best > 0
    {
        return Some(language);
    }
    let mut fallback = vec![desktop.unwrap_or(Language::English), Language::English];
    fallback.dedup();
    // Only dictionaries that are here: a build that fetches them does not fetch two to guess.
    fallback.retain(|language| language.available());
    if fallback.is_empty() {
        return None;
    }
    let spellers: Vec<Speller> = fallback
        .iter()
        .map(|l| Speller::new(*l, BTreeSet::new()))
        .collect();
    let lexicons: Vec<&dyn Lexicon> = spellers.iter().map(|s| s as &dyn Lexicon).collect();
    grind_core::spell::guess(&sample, &lexicons).map(|at| fallback[at])
}

/// The language one paragraph is in, judged by its common words alone (`Common`), so it loads
/// no dictionary: `None` unless one language's words occur at least twice and more often than
/// any other's. What decides which language's grammar rules run on it (`doc/grammar.md`
/// decision 4).
#[must_use]
pub fn paragraph_language(text: &str) -> Option<Language> {
    match common_counts(text).as_slice() {
        [(best, language), (next, _), ..] if *best >= 2 && best > next => Some(*language),
        _ => None,
    }
}

/// Whether `text` could be in `language` by its common words: at least one in every eight
/// words is `language`'s, and no other language's occur more often. What lets a document's stated language stand for a short
/// paragraph, and refuse it for one in a language this suite does not know (Welsh in a form
/// that states `en-GB`).
#[must_use]
pub fn paragraph_supports(text: &str, language: Language) -> bool {
    let words = grind_core::spell::words(text).len();
    let counts = common_counts(text);
    let mine = counts
        .iter()
        .find(|(_, l)| *l == language)
        .map_or(0, |(n, _)| *n);
    mine > 0 && mine * 8 >= words && counts.iter().all(|(n, _)| *n <= mine)
}

/// How many of each language's common words `text` has, most first.
fn common_counts(text: &str) -> Vec<(usize, Language)> {
    let words: Vec<String> = grind_core::spell::words(text)
        .into_iter()
        .map(|range| text.chars().skip(range.start).take(range.len()).collect())
        .collect();
    common_counts_of(&words)
}

/// How many of `words` are each language's common words, most first; a tie keeps
/// [`Language::ALL`]'s order.
fn common_counts_of(words: &[String]) -> Vec<(usize, Language)> {
    let mut counts: Vec<(usize, Language)> = Language::ALL
        .iter()
        .map(|&language| {
            let common = Common(language);
            (words.iter().filter(|w| common.knows(w)).count(), language)
        })
        .collect();
    counts.sort_by_key(|&(count, _)| std::cmp::Reverse(count));
    counts
}

/// A language's commonest short words — articles, pronouns, particles, the forms of *to be* —
/// chosen to be that language's alone where they can be: `la` is French, Spanish and Italian at
/// once and is in none of the lists, `die` and `und` are only German. None has a single letter,
/// because a one-letter word is never a candidate (`doc/spelling.md`, decision 3). What [`guess`]
/// votes with before it loads anything.
struct Common(Language);

impl Common {
    fn words(&self) -> &'static [&'static str] {
        match self.0 {
            Language::English => &[
                "the", "and", "of", "is", "that", "it", "for", "with", "be", "at", "by", "this",
                "have", "from", "or", "are", "not", "but", "which", "you", "we", "they", "he",
                "she", "his", "her", "would", "there", "their", "been", "has", "were", "can",
                "what", "if", "my", "these", "about", "should", "who",
            ],
            Language::German => &[
                "der", "die", "das", "und", "ist", "nicht", "ein", "eine", "einen", "dem", "den",
                "zu", "mit", "sich", "auf", "für", "von", "auch", "im", "sie", "wir", "ich", "er",
                "sind", "war", "wird", "werden", "aber", "oder", "wenn", "noch", "nach", "bei",
                "aus", "wie", "dass", "nur", "haben",
            ],
            Language::French => &[
                "les", "des", "du", "est", "et", "une", "dans", "pour", "pas", "qui", "sur", "au",
                "aux", "avec", "ce", "cette", "elle", "nous", "vous", "ils", "elles", "plus",
                "par", "je", "été", "être", "très", "leur", "sont", "mon", "avez", "avons",
                "aussi", "comme", "tout", "fait", "était", "ces", "peut", "quand",
            ],
            Language::Spanish => &[
                "el", "los", "las", "es", "en", "está", "están", "pero", "más", "muy", "también",
                "cuando", "hay", "eso", "esto", "fue", "yo", "él", "ella", "ellos", "ellas",
                "hasta", "sin", "usted", "porque", "qué", "cómo", "tiene", "tienen", "puede",
                "hacer", "todo", "bien", "aquí", "ahora", "mucho", "estos", "nosotros", "pues",
                "donde",
            ],
            Language::Italian => &[
                "il", "gli", "della", "delle", "dei", "degli", "che", "non", "per", "sono",
                "anche", "più", "questo", "questa", "nel", "nella", "alla", "alle", "sul", "io",
                "lui", "lei", "noi", "voi", "loro", "essere", "stato", "molto", "perché", "hanno",
                "ho", "abbiamo", "anni", "fare", "così", "dove", "tutto", "sempre", "allora",
                "questi",
            ],
            Language::Portuguese => &[
                "os", "um", "uma", "não", "em", "com", "isso", "isto", "também", "muito", "ele",
                "ela", "eles", "elas", "eu", "você", "foi", "são", "mas", "seu", "sua", "pelo",
                "pela", "ao", "aos", "já", "só", "então", "há", "nós", "ainda", "tem", "têm",
                "fazer", "aqui", "agora", "onde", "pode", "muitos", "mesmo",
            ],
            Language::Polish => &[
                "nie", "się", "jest", "że", "od", "za", "jak", "ale", "czy", "tak", "już", "jego",
                "jej", "był", "była", "było", "są", "przez", "przy", "dla", "tylko", "bardzo",
                "może", "jeszcze", "gdy", "które", "który", "która", "oraz", "także", "tym",
                "tego", "jestem", "też", "być", "mnie", "kiedy", "więc", "jako",
            ],
        }
    }

    fn knows(&self, word: &str) -> bool {
        self.words().contains(&word.to_lowercase().as_str())
    }
}

/// [`choose`] a language and attach a [`Speller`] for it — with the person's own words
/// ([`personal::load`]) — to `app`: that language alone when it was `named`, otherwise that one
/// first and [`Speller::every`] other after it. The speller is handed back too, so a shell can
/// [`Speller::accept`] a word into it. With nothing to check in, `app` is left checking nothing.
pub fn attach(
    app: &(impl Spelled + ?Sized),
    named: Option<Language>,
) -> Result<(Choice, Arc<Speller>), Unchecked> {
    match choose(app, named) {
        Ok(choice) if !choice.language.available() => {
            app.set_lexicon(None);
            Err(Unchecked::NotLoaded(choice.language))
        }
        Ok(choice) => {
            let speller = Arc::new(if choice.every() {
                warm();
                Speller::every(choice.language, personal::load())
            } else {
                Speller::new(choice.language, personal::load())
            });
            app.set_lexicon(Some(speller.clone()));
            Ok((choice, speller))
        }
        Err(why) => {
            app.set_lexicon(None);
            Err(why)
        }
    }
}

/// Parse every dictionary on a thread of its own, once a process — about a quarter of a second
/// and 57 MB in all, Polish half of both — so the first word the document's own language does
/// not know does not wait for six more to load. A build with no threads (the browser) parses a
/// dictionary as it arrives instead.
fn warm() {
    #[cfg(not(target_family = "wasm"))]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let _ = std::thread::Builder::new()
                .name("grind-spell-warm".into())
                .spawn(|| {
                    for language in Language::ALL.into_iter().filter(|l| l.available()) {
                        // Parsed for the cache; the dictionary itself is not wanted here.
                        let _ = language.dictionary();
                    }
                });
        });
    }
}

/// What somebody has said about spelling for one window — a shell's Spelling menu, `:spell`.
/// The session's rather than the document's: the document's own language is read and never
/// written (`doc/spelling.md`, "Setting the document's language").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Setting {
    /// A word any dictionary knows is right, with [`choose`]'s language — the one the document
    /// states, else the one whose dictionary knows most of its words — asked first and
    /// suggesting. The default: checking in one language alone has to be asked for.
    #[default]
    Automatic,
    /// That language alone.
    In(Language),
    Off,
}

impl Setting {
    /// Every choice, in the order a menu lists them.
    pub const ALL: [Setting; Language::ALL.len() + 2] = {
        let mut all = [Setting::Automatic; Language::ALL.len() + 2];
        let mut at = 0;
        while at < Language::ALL.len() {
            all[at + 1] = Setting::In(Language::ALL[at]);
            at += 1;
        }
        all[Language::ALL.len() + 1] = Setting::Off;
        all
    };

    /// `auto`, `off`, or a dictionary's tag — what a menu's state and a typed command carry.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            Setting::Automatic => "auto",
            Setting::In(language) => language.tag(),
            Setting::Off => "off",
        }
    }

    /// The other way round, taking any tag [`Language::from_tag`] does — `de` as well as
    /// `de-DE`. `None` for a word that is none of them.
    pub fn from_tag(tag: &str) -> Option<Setting> {
        match tag.trim() {
            "auto" | "automatic" | "all" | "any" => Some(Setting::Automatic),
            "off" | "none" => Some(Setting::Off),
            tag => Language::from_tag(tag).map(Setting::In),
        }
    }

    /// What a status bar's picker says: `Spelling: DE`. The word is there because a language alone
    /// reads as the one the window speaks.
    #[must_use]
    pub fn chip(self) -> String {
        match self {
            Setting::Automatic => tr!("Spelling: all").to_owned(),
            Setting::In(language) => tr!("Spelling: {language}", language = language.code()),
            Setting::Off => tr!("Spelling: off").to_owned(),
        }
    }

    /// What a menu calls it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Setting::Automatic => tr!("All languages"),
            Setting::In(language) => language.name(),
            Setting::Off => tr!("Off"),
        }
    }

    /// Attach what this setting means to `app`: `Ok(None)` when it is [`Setting::Off`] and
    /// nothing is checked, otherwise [`attach`]'s answer.
    pub fn apply(
        self,
        app: &(impl Spelled + ?Sized),
    ) -> Result<Option<(Choice, Arc<Speller>)>, Unchecked> {
        match self {
            Setting::Off => {
                app.set_lexicon(None);
                Ok(None)
            }
            Setting::Automatic => attach(app, None).map(Some),
            Setting::In(language) => attach(app, Some(language)).map(Some),
        }
    }
}

/// Whether a window checking in `current` should [`Setting::apply`] again because the document
/// has grown into another language — the first sentences typed into an empty window deciding
/// it rather than the desktop's language. Only while the setting is automatic and the language
/// only a guess, and only below [`GUESS_SAMPLE`] words, past which a guess
/// cannot change; `words` is the document's count, which every shell already has for its
/// status bar.
pub fn reguess(
    app: &(impl Spelled + ?Sized),
    setting: Setting,
    current: Choice,
    words: usize,
) -> bool {
    let guessing = matches!(current.source, Source::Guessed | Source::Default);
    if setting != Setting::Automatic || !guessing || words > GUESS_SAMPLE {
        return false;
    }
    choose(app, None)
        .is_ok_and(|now| now.language != current.language && now.source == Source::Guessed)
}

/// [`attach`] in the document's own language, unless a dictionary is attached already — what a
/// shell with no spelling interface of its own calls before it lints, so its problems pane lists
/// misspellings too. Quietly does nothing when there is nothing to check in.
pub fn ensure(app: &(impl Spelled + ?Sized)) {
    if app.spelling_language().is_none() {
        let _ = attach(app, None);
    }
}

/// Whether spelling is checked at all, and in what: the settings `spelling.spreadsheet` and
/// `spelling.text` (`doc/settings.md`), the person's and never the document's.
pub mod preference {
    use super::{Language, Setting};
    use grind_core::{DocumentKind, Settings, tr, tr_later};

    /// Whether `tag` names a language this build has a dictionary for, whose words it may still
    /// have to fetch.
    #[must_use]
    pub fn has_dictionary(tag: &str) -> bool {
        Language::from_tag(tag).is_some()
    }

    /// This process's settings, with the languages checked: what a window or a command reports
    /// the problems of.
    #[must_use]
    pub fn settings() -> Settings {
        Settings::read(|name| std::env::var_os(name), has_dictionary)
    }

    /// The setting for `kind`, `None` for a kind that is not spell-checked.
    #[must_use]
    pub fn key(kind: DocumentKind) -> Option<&'static str> {
        match kind {
            DocumentKind::Spreadsheet => Some("spelling.spreadsheet"),
            DocumentKind::Text => Some("spelling.text"),
            DocumentKind::Presentation => None,
        }
    }

    /// What `settings` say about `kind`.
    #[must_use]
    pub fn of(settings: &Settings, kind: DocumentKind) -> Setting {
        key(kind)
            .and_then(|key| settings.value(key))
            .and_then(Setting::from_tag)
            .unwrap_or_default()
    }

    /// The remembered setting for `kind` — [`Setting::Automatic`] when nothing was ever chosen.
    #[must_use]
    pub fn load(kind: DocumentKind) -> Setting {
        of(&settings(), kind)
    }

    /// Remember `setting` for `kind`.
    ///
    /// # Errors
    /// As [`Settings::remember`], to be said as it is.
    pub fn save(kind: DocumentKind, setting: Setting) -> Result<(), String> {
        let Some(key) = key(kind) else { return Ok(()) };
        Settings::remember(&[(key, Some(vec![setting.tag().to_owned()]))])
    }

    /// How a window's Preferences shows one setting.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Control {
        Switch,
        /// One of these, each `(value, label)`.
        Choice(Vec<(&'static str, &'static str)>),
        /// Typed; a list of rules separated by commas.
        Text,
    }

    /// One row of Preferences.
    #[derive(Debug)]
    pub struct Preference {
        pub key: &'static str,
        /// What the row is called, under the heading of its [`Section`].
        pub title: &'static str,
        /// The setting as a sentence, for a client that shows no heading beside the row.
        pub about: &'static str,
        pub control: Control,
        /// What it is now, as it would be typed.
        pub value: String,
        /// The variable that decides it, shown instead of a control that would change nothing.
        pub locked: Option<String>,
        /// The system's variable it comes from, where nobody has chosen.
        pub system: Option<&'static str>,
    }

    impl Preference {
        /// The value as a person reads it: a choice's label.
        #[must_use]
        pub fn shown(&self) -> &str {
            match &self.control {
                Control::Choice(choices) => (choices.iter())
                    .find(|(value, _)| *value == self.value)
                    .map_or(self.value.as_str(), |(_, label)| grind_core::said(label)),
                Control::Switch if self.value == "on" => tr!("On"),
                Control::Switch => tr!("Off"),
                Control::Text => &self.value,
            }
        }

        /// Which of the system's variables the value comes from, where it is one's.
        #[must_use]
        pub fn under(&self) -> Option<String> {
            self.system
                .map(|variable| tr!("Now from the system’s {variable}", variable = variable))
        }
    }

    /// The two pages of Preferences. Every setting is on one of them.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Page {
        General,
        /// What the interface speaks, and what text is checked in.
        Languages,
    }

    /// Settings under one heading.
    #[derive(Debug)]
    pub struct Section {
        pub page: Page,
        pub title: &'static str,
        /// A sentence under the heading.
        pub about: Option<&'static str>,
        pub rows: Vec<Preference>,
        /// Whether *Personal Dictionary…* follows the rows.
        pub dictionary: bool,
    }

    const LANGUAGE: &str = "language";

    /// Every section in order, and what each setting in it is called there: `None` for the
    /// setting's own sentence.
    type Layout = (
        Page,
        &'static str,
        &'static [(&'static str, Option<&'static str>)],
    );
    const SECTIONS: [Layout; 6] = [
        (
            Page::General,
            tr_later!("Documents"),
            &[("locale", None), ("document-form", None)],
        ),
        (
            Page::General,
            tr_later!("You"),
            &[("identity.name", None), ("identity.anonymous", None)],
        ),
        (
            Page::General,
            tr_later!("View"),
            &[("view.fit-on-open", None)],
        ),
        (
            Page::Languages,
            MENUS,
            &[(LANGUAGE, Some(tr_later!("Interface Language")))],
        ),
        (
            Page::Languages,
            SPELLING,
            &[
                ("spelling.text", Some(tr_later!("Text documents"))),
                ("spelling.spreadsheet", Some(tr_later!("Spreadsheets"))),
            ],
        ),
        (
            Page::Languages,
            GRAMMAR,
            &[
                ("grammar.check", None),
                ("grammar.style", None),
                ("grammar.ignore", None),
            ],
        ),
    ];
    const MENUS: &str = tr_later!("Menus and messages");
    const SPELLING: &str = tr_later!("Spelling");
    const GRAMMAR: &str = tr_later!("Grammar");

    /// Preferences, section by section.
    #[must_use]
    pub fn sections() -> Vec<Section> {
        sections_of(&settings(), |name| std::env::var_os(name))
    }

    /// [`sections`] of `settings`, `var` giving the variables.
    #[must_use]
    pub fn sections_of(
        settings: &Settings,
        var: impl Fn(&str) -> Option<std::ffi::OsString>,
    ) -> Vec<Section> {
        SECTIONS
            .iter()
            .map(|(page, title, rows)| Section {
                page: *page,
                title: grind_core::said(title),
                about: match *title {
                    MENUS => Some(tr!(
                        "The language of menus, buttons and messages, from the next start"
                    )),
                    GRAMMAR => Some(tr!("Checked in text documents, in English and German.")),
                    _ => None,
                },
                rows: (rows.iter())
                    .map(|(key, title)| preference(settings, &var, key, *title))
                    .collect(),
                dictionary: *title == SPELLING,
            })
            .collect()
    }

    fn preference(
        settings: &Settings,
        var: &impl Fn(&str) -> Option<std::ffi::OsString>,
        key: &str,
        title: Option<&'static str>,
    ) -> Preference {
        use grind_core::{Source, Takes};
        let answer = settings.answer(key);
        let setting = answer.setting;
        let control = match setting.takes {
            Takes::OnOff => Control::Switch,
            Takes::Language => Control::Choice(vec![
                ("", tr!("System")),
                ("en", "English"),
                ("de", "Deutsch"),
            ]),
            Takes::Form => Control::Choice(vec![
                ("flat", tr!("Flat XML")),
                ("package", tr!("Zip package")),
            ]),
            Takes::Spelling => Control::Choice(
                Setting::ALL
                    .iter()
                    .map(|choice| (choice.tag(), choice.label()))
                    .collect(),
            ),
            Takes::Locale | Takes::Name | Takes::Rules => Control::Text,
        };
        let unchosen = matches!(answer.source, Source::System(_) | Source::Default);
        Preference {
            key: setting.key,
            title: grind_core::said(title.unwrap_or(setting.about)),
            about: grind_core::said(setting.about),
            control,
            value: if unchosen && setting.takes == Takes::Language {
                String::new()
            } else {
                answer.values.join(", ")
            },
            locked: Settings::outranked(var, setting.key),
            system: match answer.source {
                Source::System(name) => Some(name),
                _ => None,
            },
        }
    }

    /// Remember what Preferences was given for `key`: a choice's or a switch's value, or the text
    /// typed, nothing taking the entry out of the file.
    ///
    /// # Errors
    /// As [`Settings::remember`], and when the value is not one the setting takes.
    pub fn prefer(key: &str, typed: &str) -> Result<(), String> {
        let values = typed_values(typed);
        Settings::changed("", &[(key, values.clone())], has_dictionary)?;
        Settings::remember(&[(key, values)])
    }

    /// What Preferences was given, as the settings file takes it: the words between commas,
    /// `None` for none.
    #[must_use]
    pub fn typed_values(typed: &str) -> Option<Vec<String>> {
        let words: Vec<String> = typed
            .split(',')
            .map(str::trim)
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        (!words.is_empty()).then_some(words)
    }
}

/// The person's own word list: one word per line, in `$XDG_CONFIG_HOME/grind/words`
/// (`~/.config/grind/words`, or `%APPDATA%\grind\words` on Windows). Theirs rather than any
/// document's, so one list serves every language and every document, and nothing here writes it
/// into a file it saves.
pub mod personal {
    use super::{BTreeSet, PathBuf, normalise, tr};
    use std::path::Path;

    /// Where the list lives, or `None` with no home directory to put it in.
    #[must_use]
    pub fn path() -> Option<PathBuf> {
        Some(grind_core::config_home(|name| std::env::var_os(name))?.join("grind/words"))
    }

    /// The words in a list's text: one per line, blank lines and `#` comments ignored.
    pub fn parse(text: &str) -> BTreeSet<String> {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(normalise)
            .collect()
    }

    /// The list on disk, or an empty one when there is none.
    pub fn load() -> BTreeSet<String> {
        path().map_or_else(BTreeSet::new, |path| load_at(&path))
    }

    pub(crate) fn load_at(path: &Path) -> BTreeSet<String> {
        std::fs::read_to_string(path).map_or_else(|_| BTreeSet::new(), |text| parse(&text))
    }

    /// What somebody typed as a word to add, made into one — trimmed, `’` folded to `'` — or
    /// why it is not one: nothing, or several words, since one line of the list is one word.
    /// Every client's *Add* goes through this, so each refuses the same things.
    pub fn word(typed: &str) -> Result<String, &'static str> {
        let word = normalise(typed.trim());
        match () {
            () if word.is_empty() => Err(tr!("type a word to add")),
            () if word.chars().any(char::is_whitespace) => Err(tr!("one word at a time")),
            () if word.starts_with('#') => {
                Err(tr!("a word cannot begin with #, which marks a comment"))
            }
            () => Ok(word),
        }
    }

    /// Every word on the list, sorted — what a *Personal Dictionary* view shows.
    #[must_use]
    pub fn words() -> Vec<String> {
        load().into_iter().collect()
    }

    /// `text` without the line holding `word`; every other line, comments included, as it was.
    #[must_use]
    pub fn without(text: &str, word: &str) -> String {
        let word = normalise(word.trim());
        let mut out: String = text
            .lines()
            .filter(|line| normalise(line.trim()) != word)
            .collect::<Vec<_>>()
            .join("\n");
        if !out.is_empty() {
            out.push('\n');
        }
        out
    }

    /// Take `word` off the list on disk. `Ok(false)` when it was not there, and nothing is
    /// written then.
    pub fn remove(word: &str) -> std::io::Result<bool> {
        path().map_or(Ok(false), |path| remove_at(&path, word))
    }

    pub(crate) fn remove_at(path: &Path, word: &str) -> std::io::Result<bool> {
        let Ok(existing) = std::fs::read_to_string(path) else {
            return Ok(false);
        };
        if !parse(&existing).contains(&normalise(word.trim())) {
            return Ok(false);
        }
        std::fs::write(path, without(&existing, word))?;
        Ok(true)
    }

    /// Add `word` to the list on disk — appended, so a list somebody keeps by hand keeps its
    /// order and its comments. Nothing is written when the word is already there.
    pub fn add(word: &str) -> std::io::Result<PathBuf> {
        let path = path().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "no home directory")
        })?;
        add_at(&path, word)?;
        Ok(path)
    }

    pub(crate) fn add_at(path: &Path, word: &str) -> std::io::Result<()> {
        let word = normalise(word.trim());
        let existing = std::fs::read_to_string(path).unwrap_or_default();
        if parse(&existing).contains(&word) {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut text = existing;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&word);
        text.push('\n');
        std::fs::write(path, text)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn preferences_hold_every_setting_each_with_its_control() {
        use super::preference::{Control, prefer, sections};
        let all: Vec<_> = sections().into_iter().flat_map(|one| one.rows).collect();
        let mut keys: Vec<&str> = all.iter().map(|one| one.key).collect();
        let mut listed: Vec<&str> = grind_core::SETTINGS.iter().map(|one| one.key).collect();
        keys.sort_unstable();
        listed.sort_unstable();
        assert_eq!(keys, listed, "each once");
        let form = all.iter().find(|one| one.key == "document-form").unwrap();
        let Control::Choice(choices) = &form.control else {
            panic!("{form:?}")
        };
        assert_eq!(
            choices.iter().map(|(value, _)| *value).collect::<Vec<_>>(),
            ["flat", "package"]
        );
        let grammar = all.iter().find(|one| one.key == "grammar.check").unwrap();
        assert_eq!(grammar.control, Control::Switch);
        let spelling = all.iter().find(|one| one.key == "spelling.text").unwrap();
        assert!(matches!(&spelling.control, Control::Choice(c) if c.len() == Setting::ALL.len()));
        assert!(
            prefer("document-form", "zip").is_err(),
            "refused before the file is touched"
        );
        assert!(prefer("no-such-setting", "on").is_err());
    }

    /// Whoever looks for a language finds every one of them on one page, and nothing else there.
    #[test]
    fn the_languages_page_holds_every_language_setting_and_no_other() {
        use super::preference::{Page, sections};
        use grind_core::Takes;
        let mut told = Vec::new();
        for section in sections() {
            for row in &section.rows {
                let of_language = (row.key.split('.').next())
                    .is_some_and(|word| matches!(word, "language" | "spelling" | "grammar"));
                assert_eq!(section.page == Page::Languages, of_language, "{}", row.key);
                let takes = grind_core::SETTINGS.iter().find(|one| one.key == row.key);
                if matches!(takes.unwrap().takes, Takes::Language | Takes::Spelling) {
                    assert_eq!(section.page, Page::Languages, "{}", row.key);
                }
            }
            if section.page == Page::Languages {
                let rows: Vec<&str> = section.rows.iter().map(|row| row.title).collect();
                told.push((section.title, rows[0], section.dictionary));
            }
        }
        assert_eq!(
            told,
            [
                ("Menus and messages", "Interface Language", false),
                ("Spelling", "Text documents", true),
                ("Grammar", "Check grammar in text documents", false),
            ]
        );
    }

    #[test]
    fn the_language_can_be_the_systems_again() {
        use super::preference::{Control, has_dictionary, sections_of, typed_values};
        use grind_core::Settings;
        let language = |text: &str, var: &dyn Fn(&str) -> Option<std::ffi::OsString>| {
            let settings = Settings::of_text(text, Some("de_DE"), has_dictionary);
            (sections_of(&settings, var).into_iter())
                .flat_map(|one| one.rows)
                .find(|one| one.key == "language")
                .unwrap()
        };
        let unchosen = language("", &|_| None);
        assert_eq!(
            (unchosen.value.as_str(), unchosen.system),
            ("", Some("LC_MESSAGES"))
        );
        let Control::Choice(choices) = &unchosen.control else {
            panic!("{unchosen:?}")
        };
        assert_eq!(choices[0].0, "");
        assert_eq!(typed_values(choices[0].0), None, "takes the entry out");
        let english = Some(vec!["en".to_owned()]);
        let text = Settings::changed("", &[("language", english)], has_dictionary).unwrap();
        let chosen = language(&text, &|_| None);
        assert_eq!((chosen.value.as_str(), chosen.system), ("en", None));
    }

    #[test]
    fn a_short_paragraph_supports_a_stated_language_only_with_a_word_of_it() {
        assert!(paragraph_supports("Complete the form.", Language::English));
        assert!(!paragraph_supports("", Language::English));
        // Two in twelve.
        assert!(paragraph_supports(
            "Quarterly revenue forecast and budget review for northern region sales teams meeting",
            Language::English
        ));
        assert!(!paragraph_supports("Ewch i gwestiwn 19", Language::English));
        assert!(!paragraph_supports(
            "Ich weiß, dass die Katze schläft.",
            Language::English
        ));
        // Welsh `at` is an English common word too; one in twelve words is not English.
        assert!(!paragraph_supports(
            "10. A fydd angen cymorth arnoch i gael mynediad at safle gwaith?",
            Language::English
        ));
    }

    #[test]
    fn a_paragraph_is_given_a_language_only_when_its_common_words_say_so_clearly() {
        assert_eq!(
            paragraph_language("The cat is on the mat, and it is happy."),
            Some(Language::English)
        );
        assert_eq!(
            paragraph_language("Ich glaube, dass die Katze auf der Matte ist."),
            Some(Language::German)
        );
        assert_eq!(
            paragraph_language("Quarterly report"),
            None,
            "no common word"
        );
        assert_eq!(paragraph_language("See the Anhang."), None, "only one");
        assert_eq!(
            paragraph_language("the und the die"),
            None,
            "a tie is not a language"
        );
    }
    use super::*;
    use grind_text::{App, BlockKind};

    fn english() -> Speller {
        Speller::new(Language::English, BTreeSet::new())
    }

    #[test]
    fn both_dictionaries_parse_and_know_their_own_words() {
        let en = english();
        let de = Speller::new(Language::German, BTreeSet::new());
        assert!(en.knows("receive") && en.knows("Receive") && en.knows("don't"));
        assert!(!en.knows("recieve"));
        assert_eq!(
            en.suggest("recieve").first().map(String::as_str),
            Some("receive")
        );
        // Compounds are German's whole difficulty, and the reason for Hunspell over a word list.
        for word in [
            "Rechtschreibprüfung",
            "Textverarbeitungsprogramm",
            "Straße",
            "Ärger",
        ] {
            assert!(de.knows(word), "{word}");
        }
        assert!(!de.knows("Strasse"));
        assert!(de.suggest("Strasse").contains(&"Straße".to_owned()));
    }

    #[test]
    fn every_dictionary_knows_its_own_words_and_corrects_a_slip() {
        // The words each language's checker most needs to get right: its diacritics, and for
        // French and Italian an elision joined across the apostrophe, which `’` must reach as `'`.
        let cases: [(Language, &[&str], &str, &str); 7] = [
            (
                Language::English,
                &["receive", "don't"],
                "recieve",
                "receive",
            ),
            (Language::German, &["Straße", "Ärger"], "Strasse", "Straße"),
            (
                Language::French,
                &["aujourd'hui", "l'école", "Français", "être"],
                "bonjjour",
                "bonjour",
            ),
            (
                Language::Spanish,
                &["mañana", "corazón", "España", "hablamos"],
                "holaa",
                "hola",
            ),
            (
                Language::Italian,
                &["perché", "città", "l'amico", "scrivere"],
                "ciaoo",
                "ciao",
            ),
            (
                Language::Portuguese,
                &["ação", "coração", "português", "você"],
                "voce",
                "você",
            ),
            (
                Language::Polish,
                &["cześć", "źdźbło", "gęś", "przyjaciółmi"],
                "czesc",
                "cześć",
            ),
        ];
        assert_eq!(cases.len(), Language::ALL.len());
        for (language, right, wrong, meant) in cases {
            let speller = Speller::new(language, BTreeSet::new());
            for word in right {
                assert!(speller.knows(word), "{language:?}: {word}");
            }
            assert!(!speller.knows(wrong), "{language:?}: {wrong}");
            assert!(
                speller.suggest(wrong).iter().any(|s| s == meant),
                "{language:?}: {wrong} → {meant}"
            );
        }
    }

    #[test]
    fn each_language_is_guessed_from_a_sentence_of_it() {
        let sentences = [
            (
                Language::English,
                "The house is at the end of the road and they have been there for years.",
            ),
            (
                Language::German,
                "Das Haus steht am Ende der Straße, und wir wohnen dort seit vielen Jahren.",
            ),
            (
                Language::French,
                "La maison est au bout de la rue et nous y vivons depuis des années avec eux.",
            ),
            (
                Language::Spanish,
                "La casa está al final de la calle y vivimos allí desde hace muchos años con ellos.",
            ),
            (
                Language::Italian,
                "La casa è alla fine della strada e ci abitiamo da molti anni con loro.",
            ),
            (
                Language::Portuguese,
                "A casa fica no fim da rua e nós moramos lá há muitos anos com eles.",
            ),
            (
                Language::Polish,
                "Dom jest na końcu ulicy i mieszkamy tam od wielu lat, ale nie jesteśmy sami.",
            ),
        ];
        assert_eq!(sentences.len(), Language::ALL.len());
        for (language, sentence) in sentences {
            let app = App::new();
            app.insert(0, BlockKind::Paragraph, sentence).unwrap();
            assert_eq!(
                choose(&app, None),
                Ok(Choice {
                    language,
                    source: Source::Guessed
                }),
                "{sentence}"
            );
        }
    }

    #[test]
    fn no_common_word_votes_for_two_languages_or_could_never_be_counted() {
        let mut seen = std::collections::BTreeMap::new();
        for language in Language::ALL {
            for word in Common(language).words() {
                assert!(word.chars().count() > 1, "{word} is never a candidate");
                assert_eq!(*word, word.to_lowercase(), "{word}");
                if let Some(other) = seen.insert(*word, language) {
                    panic!("{word} is in both {other:?} and {language:?}");
                }
            }
        }
    }

    #[test]
    fn a_text_with_no_common_word_is_guessed_by_the_dictionaries_it_may_load() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "Quarterly revenue forecast")
            .unwrap();
        assert_eq!(guess(&app, None), Some(Language::English));
        let app = App::new();
        app.insert(
            0,
            BlockKind::Paragraph,
            "Rechtschreibprüfung Textverarbeitung",
        )
        .unwrap();
        assert_eq!(guess(&app, Some(Language::German)), Some(Language::German));
        // French is not loaded for a German desktop, so French nouns alone are not guessed.
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "Bibliothèque municipale")
            .unwrap();
        assert_eq!(guess(&app, Some(Language::German)), None);
    }

    #[test]
    fn a_tag_names_a_language_whatever_its_region_or_spelling() {
        for tag in ["de", "de-AT", "de_DE.UTF-8", "DE"] {
            assert_eq!(Language::from_tag(tag), Some(Language::German), "{tag}");
        }
        assert_eq!(Language::from_tag("en-GB"), Some(Language::English));
        assert_eq!(Language::from_tag("pt-BR"), Some(Language::Portuguese));
        assert_eq!(Language::from_tag("pl_PL.UTF-8"), Some(Language::Polish));
        assert_eq!(Language::from_tag("nl-NL"), None);
        assert_eq!(Language::from_tag(""), None);
    }

    #[test]
    fn a_personal_word_is_known_as_listed_and_capitalised() {
        let listed = personal::parse("# mine\n  zorblax \n\nODF\n#zz\n");
        assert_eq!(
            listed,
            BTreeSet::from(["zorblax".to_owned(), "ODF".to_owned()])
        );
        let speller = Speller::new(Language::English, listed);
        assert!(speller.knows("zorblax") && speller.knows("Zorblax"));
        assert!(!speller.knows("zorbalx"));
        speller.accept("Ada’s");
        assert!(speller.knows("Ada's"));
    }

    #[test]
    fn the_list_on_disk_is_appended_to_and_loses_only_the_word_taken_off() {
        let dir = std::env::temp_dir().join(format!("grind-spell-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("grind/words");
        let read = || std::fs::read_to_string(&path).unwrap();
        assert!(personal::load_at(&path).is_empty());
        assert!(
            !personal::remove_at(&path, "zorblax").unwrap(),
            "no list yet"
        );
        personal::add_at(&path, " Ada’s ").unwrap();
        assert_eq!(read(), "Ada's\n", "its folder made, one word to a line");
        // Kept by hand, without a last line break.
        std::fs::write(&path, "# mine\nzorblax").unwrap();
        personal::add_at(&path, "quux").unwrap();
        personal::add_at(&path, "quux").unwrap();
        assert_eq!(read(), "# mine\nzorblax\nquux\n");
        assert_eq!(
            personal::load_at(&path),
            BTreeSet::from(["zorblax".to_owned(), "quux".to_owned()])
        );
        assert!(!personal::remove_at(&path, "nope").unwrap());
        assert_eq!(read(), "# mine\nzorblax\nquux\n", "nothing written");
        assert!(personal::remove_at(&path, "zorblax").unwrap());
        assert_eq!(read(), "# mine\nquux\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn answers_are_kept_until_another_dictionary_arrives_or_too_many_are() {
        let speller = english();
        let arrived = Language::ALL.iter().filter(|l| l.available()).count();
        let kept = |pairs: &[(&str, bool)]| -> HashMap<String, bool> {
            pairs.iter().map(|&(w, k)| (w.to_owned(), k)).collect()
        };
        // A kept answer is the answer, so one kept wrongly shows.
        *speller.answers.write().unwrap() = (arrived, kept(&[("receive", false)]));
        assert!(!speller.knows("receive"));
        *speller.answers.write().unwrap() = (arrived - 1, kept(&[("receive", false), ("x", true)]));
        assert!(speller.knows("receive"), "kept before a dictionary arrived");
        assert!(!speller.knows("recieve"));
        assert_eq!(
            speller.answers.read().unwrap().1,
            kept(&[("receive", true), ("recieve", false)])
        );
        let full = (0..ANSWERS_KEPT).map(|n| (n.to_string(), true)).collect();
        *speller.answers.write().unwrap() = (arrived, full);
        assert!(speller.knows("receive"));
        assert_eq!(
            speller.answers.read().unwrap().1,
            kept(&[("receive", true)])
        );
    }

    #[test]
    fn a_dictionary_is_parsed_once_for_the_process() {
        assert!(std::ptr::eq(
            Language::English.dictionary(),
            Language::English.dictionary()
        ));
    }

    #[test]
    fn a_choice_says_what_is_checked_and_why() {
        let guessed = Choice {
            language: Language::German,
            source: Source::Guessed,
        };
        assert_eq!(
            guessed.describe(),
            "every language, suggestions in Deutsch (guessed from the text)"
        );
        assert_eq!(guessed.tag(), "all");
        let named = Choice {
            source: Source::Named,
            ..guessed
        };
        assert_eq!(named.describe(), "Deutsch (chosen)");
        assert_eq!(named.tag(), "de-DE");
        assert!(
            Unchecked::NoDictionary("nl".into())
                .to_string()
                .contains("nl")
        );
        assert!(
            Unchecked::NotLoaded(Language::German)
                .to_string()
                .contains("Deutsch")
        );
    }

    #[test]
    fn a_document_with_no_spelling_attached_gets_its_own_language_and_a_chosen_one_stays() {
        let app = App::new();
        app.insert(
            0,
            BlockKind::Paragraph,
            "Das ist ein Haus mit einem roten Dach.",
        )
        .unwrap();
        ensure(&app);
        assert_eq!(app.spelling_language().as_deref(), Some("de-DE"));
        attach(&app, Some(Language::English)).unwrap();
        ensure(&app);
        assert_eq!(app.spelling_language().as_deref(), Some("en-US"));
    }

    #[test]
    fn what_preferences_was_typed_is_the_words_between_commas() {
        use preference::typed_values;
        assert_eq!(
            typed_values(" en-US , ,de "),
            Some(vec!["en-US".to_owned(), "de".to_owned()])
        );
        assert_eq!(typed_values(" , "), None);
    }

    #[test]
    fn the_language_is_named_then_stated_then_guessed() {
        let app = App::new();
        app.insert(
            0,
            BlockKind::Paragraph,
            "Das ist ein Haus mit einem roten Dach.",
        )
        .unwrap();
        assert_eq!(
            choose(&app, None),
            Ok(Choice {
                language: Language::German,
                source: Source::Guessed
            })
        );
        assert_eq!(
            choose(&app, Some(Language::English)).unwrap().source,
            Source::Named
        );
        let (choice, _) = attach(&app, None).unwrap();
        assert_eq!(choice.language, Language::German);
        assert_eq!(app.spelling_language().as_deref(), Some("de-DE"));
        app.insert(1, BlockKind::Paragraph, "Ein Fehller.").unwrap();
        let wrong = app.misspellings(0..2);
        assert_eq!(wrong.len(), 1);
        assert_eq!(wrong[0].word, "Fehller");
    }

    #[test]
    fn every_language_is_accepted_unless_one_was_asked_for() {
        let app = App::new();
        app.insert(
            0,
            BlockKind::Paragraph,
            "The letter said Straße, mañana and cześć, and one wrod.",
        )
        .unwrap();
        let (choice, speller) = attach(&app, None).unwrap();
        assert_eq!(choice.language, Language::English);
        assert!(choice.every() && speller.every);
        assert_eq!(choice.name(), "All languages");
        assert_eq!(app.spelling_language().as_deref(), Some("en-US"));
        let words = |app: &App| -> Vec<String> {
            app.misspellings(0..1).into_iter().map(|w| w.word).collect()
        };
        assert_eq!(words(&app), ["wrod"]);
        // Suggestions are the first language's.
        assert!(app.suggest("wrod").contains(&"word".to_owned()));
        let (choice, speller) = attach(&app, Some(Language::English)).unwrap();
        assert!(!choice.every() && !speller.every);
        assert_eq!(choice.name(), "English (US)");
        assert_eq!(words(&app), ["Straße", "mañana", "cześć", "wrod"]);
        let (choice, _) = Setting::In(Language::English).apply(&app).unwrap().unwrap();
        assert!(!choice.every());
        let (choice, _) = Setting::Automatic.apply(&app).unwrap().unwrap();
        assert!(choice.every());
    }

    #[test]
    fn the_personal_list_is_kept_one_word_a_line_and_loses_only_the_line_asked() {
        assert_eq!(personal::word("  Grind "), Ok("Grind".to_owned()));
        assert_eq!(personal::word("Ada’s"), Ok("Ada's".to_owned()));
        assert!(personal::word("").is_err());
        assert!(personal::word("two words").is_err());
        assert!(personal::word("#tag").is_err());
        let text = "# mine\ngrind\nODF\n";
        assert_eq!(personal::without(text, "grind"), "# mine\nODF\n");
        assert_eq!(personal::without(text, "nope"), text);
        let speller = english();
        speller.accept("grnid");
        assert!(speller.knows("grnid"));
        speller.forget("grnid");
        assert!(!speller.knows("grnid"));
    }

    #[test]
    fn a_status_bar_says_that_the_language_is_the_spellings() {
        for language in Language::ALL {
            assert_eq!(language.code(), &language.tag()[..2].to_uppercase());
        }
        assert_eq!(Setting::Automatic.chip(), "Spelling: all");
        assert_eq!(Setting::In(Language::German).chip(), "Spelling: DE");
        assert_eq!(Setting::Off.chip(), "Spelling: off");
    }

    #[test]
    fn a_menu_lists_all_languages_then_each_then_off() {
        assert_eq!(Setting::ALL[0], Setting::Automatic);
        assert_eq!(
            Setting::ALL[1..=Language::ALL.len()],
            Language::ALL.map(Setting::In)
        );
        assert_eq!(Setting::ALL.last(), Some(&Setting::Off));
    }

    #[test]
    fn a_setting_round_trips_through_its_tag_and_off_detaches() {
        for setting in Setting::ALL {
            assert_eq!(Setting::from_tag(setting.tag()), Some(setting));
        }
        for language in Language::ALL {
            assert!(
                Setting::ALL.contains(&Setting::In(language)),
                "{language:?}"
            );
        }
        assert_eq!(Setting::from_tag("de"), Some(Setting::In(Language::German)));
        assert_eq!(Setting::from_tag("klingon"), None);
        let app = App::new();
        assert!(Setting::Automatic.apply(&app).unwrap().is_some());
        assert!(app.spelling_language().is_some());
        assert!(Setting::Off.apply(&app).unwrap().is_none());
        assert_eq!(app.spelling_language(), None);
    }

    #[test]
    fn a_guess_is_reconsidered_as_the_document_grows_and_a_choice_never_is() {
        let app = App::new();
        let (first, _) = attach(&app, Some(Language::English)).unwrap();
        let guessed = Choice {
            source: Source::Default,
            ..first
        };
        app.insert(
            0,
            BlockKind::Paragraph,
            "Das ist ein Haus mit einem roten Dach.",
        )
        .unwrap();
        assert!(reguess(&app, Setting::Automatic, guessed, 8));
        assert!(
            !reguess(&app, Setting::Automatic, first, 8),
            "a named language stays"
        );
        assert!(!reguess(&app, Setting::In(Language::English), guessed, 8));
        assert!(
            !reguess(&app, Setting::Automatic, guessed, 10_000),
            "past the sample"
        );
        assert!(reguess(&app, Setting::Automatic, guessed, GUESS_SAMPLE));
        let german = Choice {
            language: Language::German,
            source: Source::Guessed,
        };
        assert!(
            !reguess(&app, Setting::Automatic, german, 8),
            "guessed the same"
        );
    }

    #[test]
    fn a_language_with_no_dictionary_is_a_problem_and_every_choice_is_a_value() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        use grind_core::Settings;
        use preference::{has_dictionary, of};
        let text = "spelling {\n    spreadsheet klingon\n    text de\n}\n";
        let settings = Settings::of_text(text, None, has_dictionary);
        assert_eq!(of(&settings, Spreadsheet), Setting::Automatic);
        assert_eq!(of(&settings, Text), Setting::In(Language::German));
        assert_eq!(settings.problems.len(), 1);
        for setting in Setting::ALL {
            let wanted = [("spelling.text", Some(vec![setting.tag().to_owned()]))];
            let changed = Settings::changed(text, &wanted, has_dictionary).expect("a value");
            assert_eq!(
                of(&Settings::of_text(&changed, None, has_dictionary), Text),
                setting
            );
        }
    }

    #[test]
    fn a_spreadsheet_is_checked_through_the_same_door() {
        let app = grind_sheet::App::new();
        let at = grind_sheet::Pos::new(0, 0);
        app.enter(
            0,
            at,
            "Das ist ein Haus mit einem Fehller.",
            grind_sheet::RecalcMode::Document,
        )
        .unwrap();
        let (choice, _) = attach(&app, None).unwrap();
        assert_eq!(choice.language, Language::German);
        let wrong = app.misspellings(None, None).unwrap();
        assert_eq!(wrong.len(), 1);
        assert_eq!(wrong[0].word, "Fehller");
        assert!(Setting::Off.apply(&app).unwrap().is_none());
        assert!(
            app.misspellings(None, None).unwrap().is_empty(),
            "{:?}",
            app.misspellings(None, None).unwrap()
        );
    }

    #[test]
    fn a_stated_language_with_no_dictionary_is_not_checked_at_all() {
        let fodt = |lang: &str| {
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:styles><style:default-style style:family="paragraph"><style:text-properties fo:language="{lang}"/></style:default-style></office:styles>
 <office:body><office:text><text:p>Hallo wereld</text:p></office:text></office:body>
</office:document>"#
            )
        };
        let app = App::new();
        app.open_bytes("a.fodt", fodt("nl").as_bytes()).unwrap();
        assert_eq!(
            choose(&app, None),
            Err(Unchecked::NoDictionary("nl".into()))
        );
        assert!(attach(&app, None).is_err());
        assert_eq!(app.spelling_language(), None);
        app.open_bytes("a.fodt", fodt("zxx").as_bytes()).unwrap();
        assert_eq!(choose(&app, None), Err(Unchecked::NoLanguage));
        app.open_bytes("a.fodt", fodt("de").as_bytes()).unwrap();
        assert_eq!(choose(&app, None).unwrap().source, Source::Stated);
    }
}
