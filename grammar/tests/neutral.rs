// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The rules that run on every paragraph, whatever its language (`doc/grammar.md` §4).

mod common;
use common::{found, found_picky, found_skipping, nothing};

#[test]
fn a_word_twice_is_found_with_the_space_before_the_second() {
    assert_eq!(found("I saw the the cat.", None), ["repeated-word: the"]);
    assert_eq!(
        found("Wir und und ihr.", Some("de-DE")),
        ["repeated-word: und"]
    );
    assert_eq!(found("The the end.", None), ["repeated-word: the"]);
}

#[test]
fn a_word_twice_that_is_right_twice_is_not() {
    nothing("He said that that was fine.", Some("en-US"));
    nothing("She had had enough.", Some("en-US"));
    nothing("Die Frauen, die die Bücher lasen.", Some("de-DE"));
    nothing("Ich weiß, dass das das Ende ist.", Some("de-DE"));
    nothing("Bora Bora is far.", None);
    nothing("Version 2 2 times.", None);
    nothing("the, the", None);
}

#[test]
fn a_space_before_punctuation_is_found() {
    assert_eq!(found("Yes , please.", None), ["space-before-punctuation: "]);
    assert_eq!(found("The end .", None), ["space-before-punctuation: "]);
    assert_eq!(
        found("Really ?", Some("en-US")),
        ["space-before-punctuation: "]
    );
}

#[test]
fn a_space_before_punctuation_that_belongs_there_is_not() {
    nothing("Vraiment ? Oui ; bien sûr !", Some("fr-FR"));
    nothing("And so on ...", None);
    nothing("It costs .50 a piece.", None);
    nothing("Thanks :)", None);
    nothing("(see below)", None);
}

#[test]
fn two_spaces_between_words_are_found() {
    assert_eq!(found("One  two.", None), ["double-space:  "]);
}

#[test]
fn spaces_that_lay_a_line_out_are_not() {
    nothing("Name\tValue", None);
    nothing("Ends here.  ", None);
    nothing("  Indented.", None);
    nothing("Day       Month       Year", None);
    nothing("Office  \u{2610}", None);
    nothing("6.1  Are instructions displayed?", None);
    nothing("The above named does         does not", None);
}

#[test]
fn two_spaces_after_a_sentence_are_a_style_finding() {
    nothing("End.  Next one.", None);
    assert_eq!(found_picky("End.  Next one.", None), ["double-space:  "]);
    nothing_picky("Item 3.  Next one.");
    nothing_picky(".  Next one.");
}

fn nothing_picky(text: &str) {
    assert_eq!(found_picky(text, None), Vec::<String>::new(), "{text}");
}

/// A path or an address is told by the whole run of text around the mark, and only that run.
#[test]
fn a_mark_inside_a_path_is_left_alone_but_not_one_beside_it() {
    nothing("Open docs,notes/index here.", None);
    nothing("Write to ann,bob@example.org now.", None);
    nothing("Set width,height=12 now.", None);
    assert_eq!(
        found("See a/b and Red,green here.", None),
        ["missing-space-after:,"]
    );
    assert_eq!(
        found("Red,green and a/b here.", None),
        ["missing-space-after:,"]
    );
    assert_eq!(
        found("See a/b\nRed,green here.", None),
        ["missing-space-after:,"]
    );
}

#[test]
fn doubled_punctuation_is_found_and_an_ellipsis_is_not() {
    assert_eq!(found("Stop!! Now.", None), ["repeated-punctuation:!!"]);
    assert_eq!(found("Red,, green.", None), ["repeated-punctuation:,,"]);
    nothing("Wait... what?!", None);
    nothing("Well…", None);
}

#[test]
fn a_missing_space_after_punctuation_is_found() {
    assert_eq!(
        found("It ended.Then it began.", None),
        ["missing-space-after:."]
    );
    assert_eq!(
        found("Red,green and blue.", None),
        ["missing-space-after:,"]
    );
    assert_eq!(found("Why?Because.", None), ["missing-space-after:?"]);
}

#[test]
fn punctuation_inside_a_number_an_address_or_an_abbreviation_is_not() {
    nothing("It costs 1,50 or 3.14 at 10:30.", None);
    nothing("See e.g. the guide, i.e. this one.", None);
    nothing("Mail ann@example.org or visit www.example.org/help.", None);
    nothing("Open lib.rs and README.md now.", None);
    nothing("Rule z.B. gilt, d.h. immer.", Some("de-DE"));
    nothing("John 3:16 says so.", None);
}

#[test]
fn a_sentence_starting_in_lowercase_is_found() {
    assert_eq!(
        found("It rained. then it stopped.", None),
        ["sentence-start-lowercase:then"]
    );
    assert_eq!(
        found("Really? yes.", None),
        ["sentence-start-lowercase:yes"]
    );
}

#[test]
fn a_lowercase_word_after_an_abbreviation_or_a_number_is_not_a_sentence_start() {
    nothing("Fruit, e.g. apples, etc. and more.", Some("en-US"));
    nothing("Bring tools, i.e. a hammer.", Some("en-US"));
    nothing("Am 3. oktober war es.", Some("de-DE"));
    nothing("Das ist z. B. gut, bzw. besser.", Some("de-DE"));
    nothing("Buy an iPhone. iPads too.", None);
    nothing("Wait... then go.", None);
    nothing("He said, “Go.” then left.", None);
}

/// Opt-in: a bracket is often closed a paragraph or a table cell later, which one paragraph
/// cannot see (`doc/grammar.md` §6).
#[test]
fn an_unpaired_bracket_is_found_when_asked_for() {
    assert_eq!(
        found_picky("See the note (below.", None),
        ["unpaired-bracket:("]
    );
    assert_eq!(found_picky("It works) well.", None), ["unpaired-bracket:)"]);
    nothing("See the note (below.", None);
}

#[test]
fn a_list_label_or_a_smiley_is_not_an_unpaired_bracket() {
    nothing("a) the first point", None);
    nothing("1) the first point", None);
    nothing("Thanks :) see you", None);
    nothing("Paired (as here) and (here).", None);
}

/// What the gov.uk corpus drew that was not wrong (`doc/grammar.md` §6).
#[test]
fn names_symbols_abbreviations_and_labels_from_the_corpus_are_left_alone() {
    nothing("Find it on GOV.UK or Gov.UK today.", Some("en-GB"));
    nothing("Exposure value (LEP,d 85 dB).", Some("en-GB"));
    nothing("Creative industries (inc. fashion design).", Some("en-GB"));
    nothing("Quote the DfE ref. number here.", Some("en-GB"));
    nothing("No more than 5 per cent. of the total.", Some("en-GB"));
    nothing("Is it shared? e.g. by panels.", Some("en-GB"));
    nothing("Points c) one and d) another.", Some("en-GB"));
    nothing("First line\nd) the next", Some("en-GB"));
}

#[test]
fn what_the_corpus_drew_that_was_wrong_is_still_found() {
    assert_eq!(
        found("A Local Governing Body,who is not one.", Some("en-GB")),
        ["missing-space-after:,"]
    );
    assert_eq!(
        found("You need a licence. or explain why.", Some("en-GB")),
        ["sentence-start-lowercase:or"]
    );
    assert_eq!(
        found_picky("Read it (HSE - L26)).", Some("en-GB")),
        ["unpaired-bracket:)"]
    );
}

/// A range the document says is not prose — a run of code, a link — is one opaque piece: no rule
/// reads punctuation inside it or treats it as a word (`doc/grammar.md` decision 1).
#[test]
fn a_skipped_range_is_opaque_to_every_rule() {
    // `the .xlsx file`, with `.xlsx` a run of code.
    assert!(
        found_skipping("Open the .xlsx file.", 9..14).is_empty(),
        "{:?}",
        found_skipping("Open the .xlsx file.", 9..14)
    );
    // `every # and ? in it`, with `?` code.
    assert!(
        found_skipping("Every # and ? is a digit.", 12..13).is_empty(),
        "{:?}",
        found_skipping("Every # and ? is a digit.", 12..13)
    );
    // A rule still fires beside it, on what is prose.
    assert_eq!(
        found_skipping("Open the the .xlsx file.", 13..18),
        ["repeated-word: the"]
    );
}

#[test]
fn a_file_name_after_a_space_is_not_punctuation() {
    nothing("This is the plan for reading .xlsx files.", None);
    nothing("Edit the .grind file in any editor.", None);
}

/// What our own docs drew that was code or notation, not prose (`doc/grammar.md` §6).
#[test]
fn paths_namespaces_and_footnote_keys_are_left_alone() {
    nothing("It returns formula::trace::Trace here.", None);
    nothing("The element chart:axis takes chart:dimension.", None);
    nothing(
        "It is checked against the dictionaries. ᵖᵐ Where it says so.",
        None,
    );
}

#[test]
fn a_colon_before_a_capital_still_wants_a_space() {
    assert_eq!(found("Note:This is it.", None), ["missing-space-after::"]);
}

#[test]
fn a_ratio_written_with_spaces_is_not_a_space_before_a_colon() {
    nothing("The ascent : descent ratio is 1825 : 443 here.", None);
    nothing("Time taken (Hrs : Mins)", None);
    assert_eq!(found("Location :", None), ["space-before-punctuation: "]);
}

/// A rule the person ignored finds nothing, and the setting says which rules those are.
#[test]
fn an_ignored_rule_finds_nothing() {
    use grind_core::grammar::Paragraph;
    use grind_grammar::setting::Setting;
    let paragraph = Paragraph {
        text: "It is the the best.",
        skip: &[],
        language: Some("en"),
    };
    let rules = |setting: &Setting| -> Vec<String> {
        grind_grammar::checker(setting)
            .expect("grammar is on")
            .check(&paragraph)
            .into_iter()
            .map(|finding| finding.rule)
            .collect()
    };
    assert_eq!(rules(&Setting::default()), ["builtin:repeated-word"]);
    let ignoring = Setting {
        ignored: vec!["builtin:repeated-word".into()],
        ..Setting::default()
    };
    assert_eq!(rules(&ignoring), Vec::<String>::new());
    let off = Setting {
        check: false,
        ..Setting::default()
    };
    assert!(grind_grammar::checker(&off).is_none());
}

#[test]
fn a_path_reaches_the_whole_chunk_around_the_mark() {
    nothing("Open x/red,green here.", None);
    nothing("Open red,green/x here.", None);
    nothing("Open a/x.red,green here.", None);
}

#[test]
fn words_with_apostrophes_and_hyphens_are_still_words() {
    for text in [
        "I don't,stop.",
        "It’s,fine.",
        "A well-known,fine thing.",
        "Go,stop.",
        "Stop,go.",
    ] {
        assert_eq!(found(text, None), ["missing-space-after:,"], "{text}");
    }
}

#[test]
fn a_side_that_is_not_a_word_of_letters_is_left_alone() {
    nothing("Then ab2,cd came.", None);
    nothing("Then cd,ab2 came.", None);
    nothing("Then red,55 came.", None);
    nothing("Then 12,ab came.", None);
    nothing("Wait --,ab came.", None);
    nothing("Write to J.Smith now.", None);
}

#[test]
fn each_language_has_its_own_abbreviations_and_last_words() {
    assert_eq!(
        found("Visit the bearb. version here.", Some("en-US")),
        ["sentence-start-lowercase:version"]
    );
    assert_eq!(
        found("Es dauert approx. lange hier.", Some("de-DE")),
        ["sentence-start-lowercase:lange"]
    );
    nothing("Visit the bearb. version here.", None);
    nothing("It was the war. then it ended.", Some("en-US"));
    nothing("Komm her. dann gehen wir.", Some("de-DE"));
    assert_eq!(
        found("Zork her. blip qqq.", None),
        ["sentence-start-lowercase:blip"]
    );
    assert_eq!(
        found("Er sagte es. dann ging er.", None),
        ["sentence-start-lowercase:dann"]
    );
}

#[test]
fn a_long_number_or_numeral_before_a_stop_ends_no_sentence() {
    nothing("It was 12345. then more.", None);
    nothing("King XVIII. then ruled.", None);
}

#[test]
fn a_domain_after_a_stop_is_not_a_sentence_start() {
    nothing("We finished. forum.de was down.", None);
}

#[test]
fn only_a_plain_space_after_a_stop_starts_a_sentence() {
    nothing("It ended.\tthen it went on.", None);
}

#[test]
fn a_smiley_closes_or_opens_nothing_and_a_label_stands_alone() {
    let none = |text: &str| assert_eq!(found_picky(text, None), Vec::<String>::new(), "{text}");
    none("Thanks :) see you");
    none("So sad :( today");
    none("a) the first point");
    none("iv) the fourth point");
    none("First line\nd) the next");
    assert_eq!(found_picky("Read xyz) now.", None), ["unpaired-bracket:)"]);
    assert_eq!(found_picky("Read it,a) now.", None), ["unpaired-bracket:)"]);
    assert_eq!(found_picky("Read (a) now.", None), Vec::<String>::new());
}

#[test]
fn a_skipped_range_reaches_only_the_words_it_touches() {
    assert_eq!(found_skipping("x the the", 0..2), ["repeated-word: the"]);
    assert_eq!(found_skipping("the the x", 7..9), ["repeated-word: the"]);
}
