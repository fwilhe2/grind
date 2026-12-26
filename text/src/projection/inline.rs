// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A paragraph's runs as one string, and back (`doc/dsl.md` §3.6). **\[ODT\]**
//!
//! Beside `markdown.rs` rather than in it: that module answers what a character just typed
//! completed, for typing only; parsing and printing whole strings are different questions. The
//! marker table is shared, read from [`Emphasis::markers`] and [`Emphasis::style`].
//!
//! ## The grammar
//!
//! ```text
//! plain words                        one Run::Text with no formatting
//! **bold**  *italic*  __under__      one emphasis, from markdown.rs's table
//! ~~struck~~  `code`
//! [words]{bold=#true size=14pt}      anything the markers cannot say
//! [words](https://example.org)       text:a
//! {#intro}                           text:bookmark — an anchor, zero characters wide
//! \*  \[  \\                         a literal marker character
//! ```
//!
//! A `\t` in the KDL string is a `text:tab` and a `\n` a `text:line-break`; KDL escapes them, so
//! no notation is needed (§3.5).
//!
//! ## Three rules that make it total
//!
//! * One emphasis per marker pair, nothing nested: bold and italic together is `[x]{bold=#true
//!   italic=#true}`, never `***x***`, which needs CommonMark's delimiter-run heuristic to read.
//!   Marker content is literal and the parser never recurses, so every string has one reading.
//! * The writer escapes, so the reader may be simple: a marker the reader sees was meant. An
//!   unclosed `*` in a hand-written file is an asterisk.
//! * A raw KDL string turns the notation off (§3.5): `#"a literal ** stays"#`. The writer uses it
//!   for plain text that would otherwise need many backslashes, which is why [`read`] takes a
//!   `raw` flag.

use crate::markdown::Emphasis;
use crate::model::Run;
use crate::style::CharStyle;

/// Every character the notation can begin with, which decides whether a string is worth writing
/// raw. Not the escape set: [`escape`] looks ahead, since `_` alone and `{` without `#` open
/// nothing.
const SPECIAL: [char; 8] = ['\\', '*', '_', '~', '`', '[', '{', '^'];

/// The emphases, longest marker first, so `**` is tried before `*`.
const BY_LENGTH: [Emphasis; 5] = [
    Emphasis::Bold,
    Emphasis::Underline,
    Emphasis::Strike,
    Emphasis::Italic,
    Emphasis::Code,
];

/// A block's runs as one string, plus whether it should be written as a **raw** KDL string.
pub(crate) struct Inline {
    pub text: String,
    /// True when the string carries no notation and holds a character that would otherwise need
    /// escaping.
    pub raw: bool,
}

/// Spell a block's runs as one string, or `None` when a run has no spelling — an image, the text
/// projection's named gap (`doc/projection-text.md`).
#[must_use]
pub(crate) fn write(runs: &[Run]) -> Option<Inline> {
    let mut text = String::new();
    let plain = spell(runs, false, &mut text)?;
    // Not raw with a newline (a KDL multi-line string, with its own dedenting) or a tab (invisible
    // in the file). `plain` means every backslash in `text` is one `escape` added and `unescape`
    // removes, so the raw form is the same characters.
    let raw = plain
        && text.contains(SPECIAL)
        && !text.contains(['\n', '\t'])
        && !text.contains("\"#")
        && !text.ends_with('"');
    if raw {
        text = unescape(&text);
    }
    Some(Inline { text, raw })
}

/// `runs` onto `text`, escaped; whether every run was plain. In a note (`in_note`) a `]` is
/// escaped too, so the note's bracket finds its end, and a line break is `\` and a newline, since
/// a newline alone starts the note's next paragraph.
fn spell(runs: &[Run], in_note: bool, text: &mut String) -> Option<bool> {
    let close = |c: char| if in_note { vec![c, ']'] } else { vec![c] };
    let prose: &[char] = if in_note { &[']'] } else { &[] };
    // A raw string is possible only while every run is unformatted.
    let mut plain = true;
    for run in runs {
        match run {
            Run::Tab => text.push('\t'),
            Run::Break if in_note => text.push_str("\\\n"),
            Run::Break => text.push('\n'),
            Run::Bookmark { name } => {
                plain = false;
                text.push_str("{#");
                text.push_str(&escape(name, &close('}')));
                text.push('}');
            }
            Run::Image { .. } => return None,
            // A field is spelled as the text it shows; the element is a named gap
            // (`doc/projection-text.md`).
            Run::Kept { text: shown, .. } => text.push_str(&escape(shown, prose)),
            Run::Note(note) => {
                plain = false;
                spell_note(note, text)?;
            }
            Run::Text {
                text: body,
                style,
                props,
                href,
            } => match spelling(style.as_deref(), props, href.as_deref()) {
                Spelling::Plain => text.push_str(&escape(body, prose)),
                Spelling::Marked(emphasis) => {
                    plain = false;
                    text.push_str(emphasis.markers());
                    text.push_str(&escape(body, prose));
                    text.push_str(emphasis.markers());
                }
                Spelling::Attributes => {
                    plain = false;
                    text.push('[');
                    text.push_str(&escape(body, &[']']));
                    text.push(']');
                    match (href, style.is_none() && props.is_plain()) {
                        // The `(url)` shorthand, for a run that is only a link.
                        (Some(url), true) => {
                            text.push('(');
                            text.push_str(&escape(url, &close(')')));
                            text.push(')');
                        }
                        _ => attributes(text, style.as_deref(), props, href.as_deref()),
                    }
                }
            },
        }
    }
    Some(plain)
}

/// `^[…]`: a footnote's paragraphs, one a line, each led by `{style=…}` when it is not in its
/// class's own style; then `{endnote=#true}` for an endnote and `{mark="*"}` for a mark of its
/// own. Its number is not spelled: reading counts it.
fn spell_note(note: &crate::marginal::Note, text: &mut String) -> Option<()> {
    let own = if note.endnote { "Endnote" } else { "Footnote" };
    text.push_str("^[");
    for (at, paragraph) in note.read().iter().enumerate() {
        if at > 0 {
            text.push('\n');
        }
        let mut body = String::new();
        spell(&paragraph.runs, true, &mut body)?;
        // `^[]` is a note with no paragraph, so a lone empty one names its style.
        let lone = note.paragraphs.len() == 1 && body.is_empty();
        match paragraph
            .style
            .as_deref()
            .filter(|style| *style != own || lone)
        {
            Some(style) => {
                text.push_str("{style=");
                text.push_str(&quote(style));
                text.push('}');
            }
            // A literal `{` leading the paragraph would read as its attributes.
            None if body.starts_with('{') && !body.starts_with("{#") => text.push('\\'),
            None => {}
        }
        text.push_str(&body);
    }
    text.push(']');
    let mut attributes = Vec::new();
    if note.endnote {
        attributes.push("endnote=#true".to_owned());
    }
    if let Some(label) = &note.label {
        attributes.push(format!("mark={}", quote(label)));
    }
    if !attributes.is_empty() {
        text.push('{');
        text.push_str(&attributes.join(" "));
        text.push('}');
    }
    Some(())
}

/// Read a string back into runs. With `raw` (the KDL string was `#"…"#`) the notation is off, and
/// only tab and line break become runs of their own.
#[must_use]
pub(crate) fn read(text: &str, raw: bool) -> Vec<Run> {
    let chars: Vec<char> = text.chars().collect();
    let mut runs = Vec::new();
    let mut buffer = String::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        // Tab and break first: they are elements, not notation, so a raw string has them too.
        if c == '\t' || c == '\n' {
            flush(&mut runs, &mut buffer);
            runs.push(if c == '\t' { Run::Tab } else { Run::Break });
            at += 1;
            continue;
        }
        if raw {
            buffer.push(c);
            at += 1;
            continue;
        }
        match c {
            // A line break in a note, whose newline alone starts its next paragraph.
            '\\' if chars.get(at + 1) == Some(&'\n') => {
                flush(&mut runs, &mut buffer);
                runs.push(Run::Break);
                at += 2;
            }
            '\\' if at + 1 < chars.len() => {
                buffer.push(chars[at + 1]);
                at += 2;
            }
            '^' if let Some((run, next)) = note(&chars, at) => {
                flush(&mut runs, &mut buffer);
                runs.push(run);
                at = next;
            }
            '{' => {
                if let Some((name, next)) = bookmark(&chars, at) {
                    flush(&mut runs, &mut buffer);
                    runs.push(Run::Bookmark { name });
                    at = next;
                } else {
                    buffer.push(c);
                    at += 1;
                }
            }
            '[' => {
                if let Some((run, next)) = bracketed(&chars, at) {
                    flush(&mut runs, &mut buffer);
                    runs.push(run);
                    at = next;
                } else {
                    buffer.push(c);
                    at += 1;
                }
            }
            '*' | '_' | '~' | '`' => {
                if let Some((run, next)) = marked(&chars, at) {
                    flush(&mut runs, &mut buffer);
                    runs.push(run);
                    at = next;
                } else {
                    buffer.push(c);
                    at += 1;
                }
            }
            _ => {
                buffer.push(c);
                at += 1;
            }
        }
    }
    flush(&mut runs, &mut buffer);
    runs
}

/// Which of the three forms a run is written in.
enum Spelling {
    Plain,
    Marked(Emphasis),
    Attributes,
}

/// A run with exactly one emphasis and nothing else gets markers; anything else not plain gets
/// attributes. Compared against `Emphasis::style()`, so "bold" means what typing `**bold**`
/// produces.
fn spelling(style: Option<&str>, props: &CharStyle, href: Option<&str>) -> Spelling {
    if style.is_some() || href.is_some() {
        return Spelling::Attributes;
    }
    if props.is_plain() {
        return Spelling::Plain;
    }
    match BY_LENGTH.iter().find(|e| e.style() == *props) {
        Some(emphasis) => Spelling::Marked(*emphasis),
        None => Spelling::Attributes,
    }
}

/// `style:text-position` for `super=#true` and `sub=#true`: what LibreOffice's own buttons set.
const SUPER: &str = "super 58%";
const SUB: &str = "sub 58%";

/// The `{…}` attribute list: every property, ODF values verbatim, a switch as `#true` when it
/// holds the notation's value.
fn attributes(out: &mut String, style: Option<&str>, props: &CharStyle, href: Option<&str>) {
    out.push('{');
    let mut first = true;
    let mut put = |name: &str, value: &str, bare: bool| {
        if !first {
            out.push(' ');
        }
        first = false;
        out.push_str(name);
        out.push('=');
        if bare {
            out.push_str(value);
        } else {
            out.push_str(&quote(value));
        }
    };
    switch(
        &mut put,
        "bold",
        "weight",
        props.font_weight.as_deref(),
        "bold",
    );
    switch(
        &mut put,
        "italic",
        "slant",
        props.font_style.as_deref(),
        "italic",
    );
    switch(
        &mut put,
        "underline",
        "underline",
        props.underline.as_deref(),
        "solid",
    );
    switch(
        &mut put,
        "strike",
        "strike",
        props.line_through.as_deref(),
        "solid",
    );
    match props.text_position.as_deref() {
        Some(SUB) => put("sub", "#true", true),
        position => switch(&mut put, "super", "position", position, SUPER),
    }
    switch(
        &mut put,
        "kerning",
        "kerning",
        props.letter_kerning.as_deref(),
        "true",
    );
    for (name, value) in [
        ("variant", props.font_variant.as_deref()),
        ("case", props.text_transform.as_deref()),
        ("spacing", props.letter_spacing.as_deref()),
        ("family", props.font_family.as_deref()),
        ("size", props.font_size.as_deref()),
        ("color", props.color.as_deref()),
        ("background", props.background.as_deref()),
        ("style", style),
        ("href", href),
    ] {
        if let Some(value) = value {
            put(name, value, false);
        }
    }
    out.push('}');
}

/// A switch-shaped property: `bold=#true` for its canonical value, `weight="600"` otherwise.
fn switch(
    put: &mut impl FnMut(&str, &str, bool),
    switch: &str,
    named: &str,
    value: Option<&str>,
    canonical: &str,
) {
    match value {
        Some(value) if value == canonical => put(switch, "#true", true),
        Some(value) => put(named, value, false),
        None => {}
    }
}

/// `{#name}` — a bookmark. Returns the name and where the notation ends.
fn bookmark(chars: &[char], at: usize) -> Option<(String, usize)> {
    if chars.get(at + 1) != Some(&'#') {
        return None;
    }
    let (name, close) = until(chars, at + 2, '}')?;
    (!name.is_empty()).then_some((unescape(&name), close + 1))
}

/// `[text](url)` or `[text]{attrs}`.
fn bracketed(chars: &[char], at: usize) -> Option<(Run, usize)> {
    let (body, close) = until(chars, at + 1, ']')?;
    let text = unescape(&body);
    match chars.get(close + 1) {
        Some('(') => {
            let (url, end) = until(chars, close + 2, ')')?;
            Some((
                Run::Text {
                    text,
                    style: None,
                    props: CharStyle::default(),
                    href: Some(unescape(&url)),
                },
                end + 1,
            ))
        }
        Some('{') => {
            let (list, end) = until(chars, close + 2, '}')?;
            let (style, props, href) = parse_attributes(&list);
            Some((
                Run::Text {
                    text,
                    style,
                    props,
                    href,
                },
                end + 1,
            ))
        }
        // `[words]` with nothing after it is not a construct — it is a bracket somebody typed.
        _ => None,
    }
}

/// `^[…]` and its attributes: a note whose paragraphs are its lines, each read as a paragraph's
/// string. Its end is the `]` that closes its `[`, counting the brackets of what is inside it.
fn note(chars: &[char], at: usize) -> Option<(Run, usize)> {
    if chars.get(at + 1) != Some(&'[') {
        return None;
    }
    let mut depth = 0;
    let mut scan = at + 1;
    let close = loop {
        match chars.get(scan)? {
            '\\' => scan += 1,
            '[' => depth += 1,
            ']' if depth == 1 => break scan,
            ']' => depth -= 1,
            _ => {}
        }
        scan += 1;
    };
    let mut next = close + 1;
    let (mut endnote, mut label) = (false, None);
    if chars.get(next) == Some(&'{')
        && chars.get(next + 1) != Some(&'#')
        && let Some((list, end)) = until(chars, next + 1, '}')
    {
        for (name, value) in pairs(&list) {
            match name.as_str() {
                "endnote" => endnote = value == "#true",
                "mark" => label = Some(value),
                _ => {}
            }
        }
        next = end + 1;
    }
    let mut paragraphs = Vec::new();
    let body = &chars[at + 2..close];
    for line in lines(body).into_iter().filter(|_| !body.is_empty()) {
        let mut style = None;
        let mut from = 0;
        if line.first() == Some(&'{')
            && line.get(1) != Some(&'#')
            && let Some((list, end)) = until(&line, 1, '}')
        {
            style = pairs(&list)
                .into_iter()
                .find_map(|(name, value)| (name == "style").then_some(value));
            from = end + 1;
        }
        let text: String = line[from..].iter().collect();
        paragraphs.push((style, read(&text, false)));
    }
    let note = crate::marginal::Note::spelled(endnote, label, &paragraphs);
    Some((Run::Note(Box::new(note)), next))
}

/// The first character, whether a backslash escapes it, and what follows.
fn next(chars: &[char]) -> Option<(bool, char, &[char])> {
    match chars {
        ['\\', c, rest @ ..] => Some((true, *c, rest)),
        [c, rest @ ..] => Some((false, *c, rest)),
        [] => None,
    }
}

/// A note's body cut at each newline no backslash escapes.
fn lines(body: &[char]) -> Vec<Vec<char>> {
    let mut lines = Vec::new();
    let mut line = Vec::new();
    let mut rest = body;
    while let Some((escaped, c, after)) = next(rest) {
        match c {
            c if escaped => line.extend(['\\', c]),
            '\n' => lines.push(std::mem::take(&mut line)),
            c => line.push(c),
        }
        rest = after;
    }
    lines.push(line);
    lines
}

/// A marker pair. The content is literal by construction, so this never recurses.
fn marked(chars: &[char], at: usize) -> Option<(Run, usize)> {
    for emphasis in BY_LENGTH {
        let markers: Vec<char> = emphasis.markers().chars().collect();
        let Some(mut rest) = chars[at..].strip_prefix(&markers[..]) else {
            continue;
        };
        // The closing run of the same markers, skipping escapes exactly as the scanner does.
        let mut content = String::new();
        while let Some((_, c, after)) = next(rest) {
            if let Some(beyond) = rest.strip_prefix(&markers[..]) {
                // An empty pair is two markers somebody typed, not an empty emphasis.
                return (!content.is_empty()).then(|| {
                    (
                        Run::Text {
                            text: content,
                            style: None,
                            props: emphasis.style(),
                            href: None,
                        },
                        chars.len() - beyond.len(),
                    )
                });
            }
            content.push(c);
            rest = after;
        }
    }
    None
}

/// Everything up to the next unescaped `end`, still escaped, and where that `end` is. An attribute
/// list has escapes of its own (`\"`), so this only skips escapes and each caller decodes:
/// [`unescape`] a body, [`pairs`] a list.
fn until(chars: &[char], from: usize, end: char) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut rest = chars.get(from..)?;
    while let Some((escaped, c, after)) = next(rest) {
        if escaped {
            out.push('\\');
        } else if c == end {
            return Some((out, chars.len() - rest.len()));
        }
        out.push(c);
        rest = after;
    }
    None
}

/// `\x` becomes `x`, everywhere — [`escape`]'s inverse.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out
}

/// The inside of a `{…}`: `name=value` pairs, values bare or `"quoted"`.
fn parse_attributes(list: &str) -> (Option<String>, CharStyle, Option<String>) {
    let mut style = None;
    let mut props = CharStyle::default();
    let mut href = None;
    for (name, value) in pairs(list) {
        let set = |slot: &mut Option<String>, canonical: &str| {
            *slot = Some(if value == "#true" {
                canonical.to_owned()
            } else {
                value.clone()
            });
        };
        match name.as_str() {
            "bold" | "weight" => set(&mut props.font_weight, "bold"),
            "italic" | "slant" => set(&mut props.font_style, "italic"),
            "underline" => set(&mut props.underline, "solid"),
            "strike" => set(&mut props.line_through, "solid"),
            "super" | "position" => set(&mut props.text_position, SUPER),
            "sub" => set(&mut props.text_position, SUB),
            "kerning" => set(&mut props.letter_kerning, "true"),
            "variant" => props.font_variant = Some(value),
            "case" => props.text_transform = Some(value),
            "spacing" => props.letter_spacing = Some(value),
            "family" => props.font_family = Some(value),
            "size" => props.font_size = Some(value),
            "color" => props.color = Some(value),
            "background" => props.background = Some(value),
            "style" => style = Some(value),
            "href" => href = Some(value),
            // An attribute with no property is dropped, as the XML reader drops unknown ones.
            _ => {}
        }
    }
    (style, props, href)
}

/// Split an attribute list into pairs, by hand: this is inside a KDL string already unescaped
/// once.
fn pairs(list: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = list.chars().collect();
    let mut out = Vec::new();
    let mut rest = &chars[..];
    while let [first, after @ ..] = rest {
        if first.is_whitespace() {
            rest = after;
            continue;
        }
        let Some(end) = rest.iter().position(|c| *c == '=' || c.is_whitespace()) else {
            break;
        };
        let (name, after) = rest.split_at(end);
        rest = after;
        let Some(bare) = after.strip_prefix(&['=']) else {
            continue;
        };
        let quoted = bare.strip_prefix(&['"']);
        rest = quoted.unwrap_or(bare);
        let mut value = String::new();
        while let Some((escaped, c, after)) = next(rest) {
            let ends = match quoted {
                Some(_) => c == '"',
                None => c.is_whitespace(),
            };
            if ends && !escaped {
                break;
            }
            value.push(c);
            rest = after;
        }
        if quoted.is_some() {
            rest = rest.get(1..).unwrap_or_default();
        }
        out.push((name.iter().collect(), value));
    }
    out
}

/// An attribute value, bare when it can be and quoted when it must. `}` is escaped inside quotes
/// too, since [`until`] finds the list's end before [`pairs`] looks at quotes.
fn quote(value: &str) -> String {
    if !value.is_empty() && !value.contains([' ', '"', '\\', '}', '=']) {
        return value.to_owned();
    }
    let mut out = String::from("\"");
    for c in value.chars() {
        // `}` is consumed by `until`, so `pairs` sees a plain one inside the quotes.
        if matches!(c, '"' | '\\' | '}') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// Backslash every character that would open a construct here, with the reader's lookahead: `_`,
/// `~` and `{` only where they would mean something (not in `snake_case`), `^` before `[`, `*`
/// always. `also` are the closers of the brackets this text goes inside — `]` in a `[…]` body or a
/// note, `)` in a URL — and empty in prose.
fn escape(text: &str, also: &[char]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        let opens = match c {
            '\\' | '*' | '`' | '[' => true,
            '_' | '~' => next == Some(*c),
            '{' => next == Some('#'),
            '^' => next == Some('['),
            c => also.contains(c),
        };
        if opens {
            out.push('\\');
        }
        out.push(*c);
    }
    out
}

fn flush(runs: &mut Vec<Run>, buffer: &mut String) {
    if !buffer.is_empty() {
        runs.push(Run::plain(std::mem::take(buffer)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled(text: &str, props: CharStyle) -> Run {
        Run::Text {
            text: text.to_owned(),
            style: None,
            props,
            href: None,
        }
    }

    /// Spelling runs and reading them back is the identity.
    fn round_trip(runs: Vec<Run>) {
        let inline = write(&runs).expect("spellable");
        assert_eq!(
            read(&inline.text, inline.raw),
            runs,
            "via {:?} (raw {})",
            inline.text,
            inline.raw
        );
    }

    #[test]
    fn plain_prose_is_itself() {
        let inline = write(&[Run::plain("hello there")]).unwrap();
        assert_eq!(inline.text, "hello there");
        assert!(!inline.raw, "nothing in it needed escaping");
        round_trip(vec![Run::plain("hello there")]);
    }

    #[test]
    fn each_emphasis_is_its_own_markers() {
        for emphasis in BY_LENGTH {
            let runs = vec![styled("x", emphasis.style())];
            let inline = write(&runs).unwrap();
            assert_eq!(
                inline.text,
                format!("{m}x{m}", m = emphasis.markers()),
                "{emphasis:?}"
            );
            round_trip(runs);
        }
    }

    /// Two emphases at once are attributes, never `***x***`.
    #[test]
    fn two_emphases_are_written_out_rather_than_nested() {
        let mut props = Emphasis::Bold.style();
        props.font_style = Some("italic".to_owned());
        let inline = write(&[styled("x", props.clone())]).unwrap();
        assert_eq!(inline.text, "[x]{bold=#true italic=#true}");
        round_trip(vec![styled("x", props)]);
    }

    #[test]
    fn a_property_the_markers_cannot_say_is_an_attribute() {
        let props = CharStyle {
            font_size: Some("14pt".to_owned()),
            color: Some("#ff4136".to_owned()),
            font_family: Some("Liberation Serif".to_owned()),
            ..Default::default()
        };
        let inline = write(&[styled("x", props.clone())]).unwrap();
        assert_eq!(
            inline.text,
            "[x]{family=\"Liberation Serif\" size=14pt color=#ff4136}"
        );
        round_trip(vec![styled("x", props)]);
    }

    /// Every property of [`CharStyle`] has a spelling. The literal names each field, so one added
    /// to the model does not compile here until it is given a value, and fails until it is spelled.
    #[test]
    fn every_property_is_spelled() {
        let some = |value: &str| Some(value.to_owned());
        let all = CharStyle {
            font_family: some("Liberation Serif"),
            font_size: some("14pt"),
            font_weight: some("600"),
            font_style: some("oblique"),
            underline: some("dotted"),
            line_through: some("solid"),
            color: some("#ff4136"),
            background: some("#ffff00"),
            letter_spacing: some("0.05cm"),
            letter_kerning: some("false"),
            text_position: some("33% 70%"),
            font_variant: some("small-caps"),
            text_transform: some("uppercase"),
            origin: crate::style::Origin::default(),
        };
        round_trip(vec![styled("x", all)]);
    }

    #[test]
    fn superscript_and_subscript_are_switches() {
        for (position, spelled) in [
            ("super 58%", "[2]{super=#true}"),
            ("sub 58%", "[2]{sub=#true}"),
            ("super 70%", "[2]{position=\"super 70%\"}"),
        ] {
            let run = styled(
                "2",
                CharStyle {
                    text_position: Some(position.to_owned()),
                    ..CharStyle::default()
                },
            );
            assert_eq!(write(std::slice::from_ref(&run)).unwrap().text, spelled);
            round_trip(vec![run]);
        }
    }

    /// A value outside the notation's vocabulary is written as its property.
    #[test]
    fn an_unusual_weight_keeps_its_own_value() {
        let props = CharStyle {
            font_weight: Some("600".to_owned()),
            underline: Some("dotted".to_owned()),
            ..Default::default()
        };
        let inline = write(&[styled("x", props.clone())]).unwrap();
        assert_eq!(inline.text, "[x]{weight=600 underline=dotted}");
        round_trip(vec![styled("x", props)]);
    }

    #[test]
    fn a_link_is_the_short_form_and_a_formatted_link_is_not() {
        let link = Run::Text {
            text: "the site".to_owned(),
            style: None,
            props: CharStyle::default(),
            href: Some("https://example.org".to_owned()),
        };
        assert_eq!(
            write(std::slice::from_ref(&link)).unwrap().text,
            "[the site](https://example.org)"
        );
        round_trip(vec![link]);

        let bold_link = Run::Text {
            text: "the site".to_owned(),
            style: None,
            props: Emphasis::Bold.style(),
            href: Some("https://example.org".to_owned()),
        };
        assert_eq!(
            write(std::slice::from_ref(&bold_link)).unwrap().text,
            "[the site]{bold=#true href=https://example.org}"
        );
        round_trip(vec![bold_link]);
    }

    #[test]
    fn a_named_style_survives_as_a_name() {
        let run = Run::Text {
            text: "x".to_owned(),
            style: Some("Emphasis".to_owned()),
            props: CharStyle::default(),
            href: None,
        };
        assert_eq!(
            write(std::slice::from_ref(&run)).unwrap().text,
            "[x]{style=Emphasis}"
        );
        round_trip(vec![run]);
    }

    #[test]
    fn a_bookmark_is_an_anchor_and_takes_no_space() {
        let runs = vec![
            Run::Bookmark {
                name: "intro".to_owned(),
            },
            Run::plain("after it"),
        ];
        assert_eq!(write(&runs).unwrap().text, "{#intro}after it");
        round_trip(runs);
    }

    #[test]
    fn a_tab_and_a_break_are_elements_rather_than_notation() {
        let runs = vec![Run::plain("a"), Run::Tab, Run::plain("b"), Run::Break];
        let inline = write(&runs).unwrap();
        assert_eq!(inline.text, "a\tb\n");
        assert!(!inline.raw, "a raw string would hide them");
        round_trip(runs);
    }

    /// The escaping rule, in both directions and at its worst.
    #[test]
    fn a_literal_marker_survives_beside_a_real_one() {
        let runs = vec![
            Run::plain("2*3*4 and "),
            styled("bold", Emphasis::Bold.style()),
            Run::plain(" [not a link] {not a mark}"),
        ];
        let inline = write(&runs).unwrap();
        assert_eq!(
            inline.text,
            "2\\*3\\*4 and **bold** \\[not a link] {not a mark}"
        );
        assert!(!inline.raw, "there is notation in it");
        round_trip(runs);
    }

    /// §3.5: a paragraph *about* markdown is a raw string, and the notation is off inside one.
    #[test]
    fn plain_text_full_of_markers_is_written_raw() {
        let runs = vec![Run::plain("a literal ** stays literal, and *this* too")];
        let inline = write(&runs).unwrap();
        assert!(inline.raw, "{:?}", inline.text);
        assert_eq!(
            inline.text, "a literal ** stays literal, and *this* too",
            "raw means the characters themselves — no backslashes"
        );
        round_trip(runs);
    }

    #[test]
    fn a_marker_with_no_partner_is_a_character() {
        assert_eq!(
            read("2*3*4", false),
            vec![
                Run::plain("2"),
                styled("3", Emphasis::Italic.style()),
                Run::plain("4")
            ]
        );
        assert_eq!(
            read("a * b", false),
            vec![Run::plain("a * b")],
            "no closing marker"
        );
        assert_eq!(
            read("**", false),
            vec![Run::plain("**")],
            "an empty pair is two characters"
        );
        assert_eq!(
            read("[words]", false),
            vec![Run::plain("[words]")],
            "a bracket with nothing after it"
        );
    }

    /// An image has no spelling, and the writer says so.
    #[test]
    fn an_image_has_no_spelling_yet() {
        let runs = vec![
            Run::plain("before"),
            Run::Image {
                mime: "image/png".to_owned(),
                data: vec![1, 2, 3],
                width: None,
                height: None,
                anchor: None,
                title: None,
                description: None,
            },
        ];
        assert!(write(&runs).is_none());
    }

    fn footnote(paragraphs: &[Vec<Run>]) -> Run {
        let paragraphs: Vec<(Option<String>, Vec<Run>)> =
            paragraphs.iter().map(|runs| (None, runs.clone())).collect();
        Run::Note(Box::new(crate::marginal::Note::spelled(
            false,
            None,
            &paragraphs,
        )))
    }

    #[test]
    fn a_note_spells_its_brackets_braces_and_line_breaks_and_reads_back() {
        round_trip(vec![
            Run::plain("see [1]"),
            footnote(&[vec![
                Run::plain("{braces} lead"),
                Run::Break,
                Run::plain("b"),
            ]]),
        ]);
        round_trip(vec![
            footnote(&[vec![Run::plain("one")], vec![Run::plain("{#two}")]]),
            Run::plain("{#after}"),
        ]);
    }

    #[test]
    fn a_backslash_before_a_newline_is_a_line_break_and_a_bookmark_may_follow_a_note() {
        assert_eq!(
            read("a\\\nb", false),
            [Run::plain("a"), Run::Break, Run::plain("b")]
        );
        let runs = read("^[n]{#x}", false);
        assert!(matches!(runs.as_slice(), [Run::Note(_), Run::Bookmark { name }] if name == "x"));
    }

    #[test]
    fn a_backslash_at_the_end_escapes_nothing_and_stays() {
        assert_eq!(read("a\\", false), [Run::plain("a\\")]);
    }

    #[test]
    fn a_marker_pair_ends_at_its_own_unescaped_closer() {
        let marked = |text: &str| {
            let chars: Vec<char> = text.chars().collect();
            marked(&chars, 1).map(|(run, end)| (run.text().to_owned(), end))
        };
        assert_eq!(marked("x**bold**y"), Some(("bold".to_owned(), 9)));
        assert_eq!(marked(r"x*a\*b*"), Some(("a*b".to_owned(), 7)));
        assert_eq!(marked("x****y"), None, "an empty pair");
        assert_eq!(marked("x**open"), None);
        assert_eq!(marked(r"x*a\"), None);
    }

    #[test]
    fn what_is_enclosed_ends_at_the_first_unescaped_end() {
        let until = |text: &str| {
            let chars: Vec<char> = text.chars().collect();
            until(&chars, 1, ']')
        };
        assert_eq!(until("[ab]c]"), Some(("ab".to_owned(), 3)));
        assert_eq!(until(r"[a\]b]"), Some((r"a\]b".to_owned(), 5)));
        assert_eq!(until("[ab"), None);
        assert_eq!(until(r"[a\"), None);
    }

    #[test]
    fn an_attribute_list_is_split_into_its_pairs() {
        let split = |list: &str| -> Vec<String> {
            pairs(list)
                .into_iter()
                .map(|(name, value)| format!("{name}:{value}"))
                .collect()
        };
        assert_eq!(split(r"a=b  c=d\ e f=g"), ["a:b", "c:d e", "f:g"]);
        assert_eq!(
            split(r#"a="b c" d="\"e\\" f=g"#),
            ["a:b c", r#"d:"e\"#, "f:g"]
        );
        assert_eq!(split(r#"word a="open"#), ["a:open"]);
        assert_eq!(split(r"a=b\"), [r"a:b\"]);
        assert_eq!(split("a= b=c word"), ["a:", "b:c"]);
        for value in ["", "a b", "a\"b", r"a\b", "a}b", "a=b", "plain"] {
            let list = quote(value).replace("\\}", "}");
            assert_eq!(
                split(&format!("x={list} y=z")),
                [format!("x:{value}"), "y:z".into()]
            );
        }
        assert_eq!(quote("plain"), "plain");
        assert_eq!(quote(r#"a"\}"#), r#""a\"\\\}""#);
    }

    #[test]
    fn only_what_would_open_something_is_escaped() {
        assert_eq!(
            escape("a_b __c ~d ~~e {f {#g ^h ^[i *j )", &[]),
            r"a_b \__c ~d \~~e {f \{#g ^h \^\[i \*j )"
        );
        assert_eq!(escape("a)", &[')']), r"a\)");
    }
}
