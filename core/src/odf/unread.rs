// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a file says that the model reading it does not, so a merge can tell whether carrying a
//! side's modelled changes over leaves something of that side behind (`doc/merge.md`).
//! **\[GENERIC\]** Which elements a model reads is the document type's to say ([`Vocabulary`]).
//!
//! Names are spelled with [`qualified`]'s prefixes whatever a document binds, and a reference to
//! an automatic style stands for what the style says: its name means nothing outside its file.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use super::context::{Attrs, Context, parse};
use super::names::{Name, Ns};
use super::package;
use crate::Result;

/// How much of an element or attribute a model reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// Nothing: it is unread with everything in it.
    None,
    /// That it is there is unread; what is in it is asked about in turn.
    Inside,
    /// It is read, and what it holds is asked about in turn; for a reference to an automatic
    /// style, that style's properties are.
    Itself,
    /// It and everything in it.
    Whole,
}

/// What one document type's model reads of `office:body`. Names are spelled `prefix:local`.
pub trait Vocabulary {
    /// An element opens. [`Vocabulary::close`] follows for one read [`Read::Itself`] or
    /// [`Read::Inside`].
    fn open(&mut self, element: &str, attribute: &dyn Fn(&str) -> Option<String>) -> Read;
    fn close(&mut self, element: &str);
    fn attribute(&self, element: &str, attribute: &str) -> Read;
    /// Whether the model reads this property of an automatic style, given as
    /// `style:text-properties@fo:color`, or it says nothing.
    fn property(&self, path: &str, value: &str) -> bool;
    /// Whether the model holds what this entry of a package is.
    fn part(&self, name: &str) -> bool;
    /// Where the walk is, for a person.
    fn place(&self) -> String;
    /// How many of the thing the element open now stands for.
    fn count(&self) -> i64;
}

/// Everything unread in a file: what it is and where, for a person, and what exactly it says,
/// with how often.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unread(BTreeMap<(String, String), i64>);

impl Unread {
    /// What `file` — a flat document, a package or a projection — says that `vocabulary` does not
    /// read. Its metadata and view settings are not looked at.
    pub fn of<V: Vocabulary + 'static>(file: &[u8], vocabulary: V) -> Result<Unread> {
        let mut sink = Sink::new(vocabulary);
        if package::is_package(file) {
            for name in package::entry_names(file) {
                let Some(bytes) = package::part(file, &name) else {
                    continue;
                };
                match name.as_str() {
                    "content.xml" | "styles.xml" => {
                        sink.scopes = vec![HashMap::new()];
                        parse(bytes.as_slice(), Box::new(Root), &mut sink)?;
                    }
                    name if name.ends_with("/content.xml") => {
                        sink.scopes = vec![HashMap::new()];
                        sink.embedded = true;
                        parse(bytes.as_slice(), Box::new(Root), &mut sink)?;
                        sink.embedded = false;
                    }
                    name if carried_elsewhere(name) || sink.vocabulary.part(name) => {}
                    name => sink.add(format!("the file {name}"), digest(&bytes), 1),
                }
            }
        } else if file.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<')
            || file.starts_with(b"\xef\xbb\xbf")
        {
            parse(file, Box::new(Root), &mut sink)?;
        } else {
            for line in String::from_utf8_lossy(file).lines() {
                if let Some(comment) = comment(line) {
                    sink.add(format!("the comment {comment}"), String::new(), 1);
                }
            }
        }
        sink.facts.0.retain(|_, count| *count != 0);
        Ok(sink.facts)
    }

    /// What this has more of or less of than `other`.
    #[must_use]
    pub fn beyond(&self, other: &Unread) -> Unread {
        let mut out = self.0.clone();
        for (fact, count) in &other.0 {
            *out.entry(fact.clone()).or_default() -= count;
        }
        out.retain(|_, count| *count != 0);
        Unread(out)
    }

    /// Whether `other` differs by all this and perhaps more.
    #[must_use]
    pub fn within(&self, other: &Unread) -> bool {
        self.0
            .iter()
            .all(|(fact, count)| other.0.get(fact) == Some(count))
    }

    /// Each thing once, for a person.
    #[must_use]
    pub fn named(&self) -> BTreeSet<String> {
        self.0.keys().map(|(named, _)| named.clone()).collect()
    }
}

/// The entries of a package read elsewhere, or that every save writes anew.
fn carried_elsewhere(name: &str) -> bool {
    matches!(
        name,
        "mimetype" | "meta.xml" | "settings.xml" | "manifest.rdf" | "layout-cache"
    ) || name.ends_with('/')
        || name.ends_with("/styles.xml")
        || name.ends_with("/meta.xml")
        || name.ends_with("/settings.xml")
        || [
            "META-INF/",
            "Thumbnails/",
            "Configurations2/",
            "ObjectReplacements/",
        ]
        .iter()
        .any(|directory| name.starts_with(directory))
}

/// The comment a projection's line ends in: from the first `//` outside a string.
fn comment(line: &str) -> Option<&str> {
    let mut quoted = false;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '/' if !quoted => {
                let rest = line.get(at..)?;
                if rest.starts_with("//") {
                    return Some(rest.trim_end());
                }
            }
            _ => {}
        }
    }
    None
}

/// What the automatic styles and bare fragments of one file say, whatever it calls them.
pub struct Spelling {
    /// The namespace declarations a fragment of the file is read under.
    declarations: String,
    styles: HashMap<String, String>,
    raw: Scope,
}

impl Spelling {
    /// The spelling of a flat document or a package's `content.xml`.
    pub fn of(document: &[u8]) -> Result<Spelling> {
        let mut sink = Sink::new(Everything);
        parse(document, Box::new(Root), &mut sink)?;
        let scope = sink.scopes.pop().unwrap_or_default();
        let styles = scope
            .keys()
            .map(|name| (name.clone(), said(&scope, name).unwrap_or_default()))
            .collect();
        let declarations = super::envelope::declarations(document).unwrap_or_default();
        let mut namespaces = String::new();
        for (prefix, uri) in declarations {
            let colon = if prefix.is_empty() { "" } else { ":" };
            let _ = write!(
                namespaces,
                " xmlns{colon}{prefix}=\"{}\"",
                super::xml::esc(&uri)
            );
        }
        Ok(Spelling {
            declarations: namespaces,
            styles,
            raw: scope,
        })
    }

    /// What the automatic style called `name` says; `None` for a name that is no automatic
    /// style's.
    #[must_use]
    pub fn style(&self, name: &str) -> Option<&str> {
        self.styles.get(name).map(String::as_str)
    }

    /// What a fragment of the file says, but for the elements and attributes `beside` names.
    #[must_use]
    pub fn fragment(&self, xml: &str, beside: fn(&str) -> bool) -> Option<String> {
        let mut sink = Sink::new(Everything);
        sink.scopes = vec![self.raw.clone()];
        sink.beside = beside;
        let wrapped = format!("<fragment{}>{xml}</fragment>", self.declarations);
        parse(wrapped.as_bytes(), Box::new(Fragment), &mut sink).ok()?;
        let (said, _) = sink
            .facts
            .0
            .into_iter()
            .map(|((_, said), n)| (said, n))
            .next()?;
        Some(said)
    }
}

/// One thing an element says: where in it (`style:text-properties@fo:color`), and what.
type Entry = (String, String);
/// A document's automatic styles, by name.
type Scope = HashMap<String, Vec<Entry>>;

struct Building {
    path: Vec<String>,
    entries: Vec<Entry>,
}

struct Sink<V> {
    vocabulary: V,
    facts: Unread,
    /// The automatic styles in reach, one scope per document open.
    scopes: Vec<Scope>,
    building: Vec<Building>,
    embedded: bool,
    beside: fn(&str) -> bool,
}

impl<V> Sink<V> {
    fn new(vocabulary: V) -> Self {
        Sink {
            vocabulary,
            facts: Unread::default(),
            scopes: vec![Scope::new()],
            building: Vec::new(),
            embedded: false,
            beside: |_| false,
        }
    }

    fn add(&mut self, named: String, said: String, count: i64) {
        *self.facts.0.entry((named, said)).or_default() += count;
    }

    /// What an attribute says: for a reference to an automatic style, what that says.
    fn value(&self, attribute: &str, value: &str) -> String {
        if refers(attribute)
            && let Some(said) = self.scopes.last().and_then(|scope| said(scope, value))
        {
            return format!("[{said}]");
        }
        // Where a package keeps an embedded document says nothing about it.
        if attribute == "xlink:href" && value.contains("Object ") {
            return "[embedded]".to_owned();
        }
        value.to_owned()
    }

    fn enter(&mut self, element: String, attrs: &Attrs) {
        let mut entries: Vec<Entry> = Vec::new();
        for (name, value) in attrs.iter() {
            let attribute = qualified(name);
            if !editing_only(&attribute) && !(self.beside)(&attribute) {
                entries.push((attribute.clone(), self.value(&attribute, value)));
            }
        }
        entries.sort();
        let Some(building) = self.building.last_mut() else {
            return;
        };
        building.path.push(element);
        let path = building.path.join("/");
        building.entries.push((path.clone(), String::new()));
        building
            .entries
            .extend(entries.into_iter().map(|(a, v)| (format!("{path}@{a}"), v)));
    }
}

/// Whether an attribute names a style, a data style or a page layout.
fn refers(attribute: &str) -> bool {
    attribute.ends_with("style-name") || attribute.ends_with("layout-name")
}

/// LibreOffice's revision-save ids, and the ids it gives what a list or table can be reached by:
/// made anew whenever it saves.
fn editing_only(attribute: &str) -> bool {
    matches!(attribute, "?:rsid" | "?:paragraph-rsid" | "xml:id")
}

fn said(scope: &Scope, name: &str) -> Option<String> {
    Some(spelled(&expanded(scope, name, 4)?))
}

fn spelled(entries: &[Entry]) -> String {
    let mut out = String::new();
    for (path, value) in entries {
        let _ = write!(out, "{path}={value};");
    }
    out
}

/// What the style called `name` says, the automatic styles it names in turn spelled out.
fn expanded(scope: &Scope, name: &str, depth: usize) -> Option<Vec<Entry>> {
    let entries = scope.get(name)?;
    Some(
        entries
            .iter()
            .map(|(path, value)| {
                let further = (depth > 0 && refers(path))
                    .then(|| expanded(scope, value, depth - 1))
                    .flatten();
                let value = match further {
                    Some(entries) => format!("{entries:?}"),
                    None => value.clone(),
                };
                (path.clone(), value)
            })
            .collect(),
    )
}

fn digest(bytes: &[u8]) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{} bytes, {:x}", bytes.len(), hasher.finish())
}

/// A name spelled with ODF's usual prefix.
fn qualified(name: &Name) -> String {
    format!("{}:{}", name.ns.prefix(), name.local)
}

/// The vocabulary of a reader that reads everything, for the walks that only want the styles.
struct Everything;

impl Vocabulary for Everything {
    fn open(&mut self, _: &str, _: &dyn Fn(&str) -> Option<String>) -> Read {
        Read::Whole
    }
    fn close(&mut self, _: &str) {}
    fn attribute(&self, _: &str, _: &str) -> Read {
        Read::Whole
    }
    fn property(&self, _: &str, _: &str) -> bool {
        true
    }
    fn part(&self, _: &str) -> bool {
        true
    }
    fn place(&self) -> String {
        String::new()
    }
    fn count(&self) -> i64 {
        1
    }
}

type Child<V> = Option<Box<dyn Context<Sink<V>>>>;

/// Above the root element.
struct Root;

impl<V: Vocabulary + 'static> Context<Sink<V>> for Root {
    fn start_child(&mut self, _: &Name, _: &Attrs, _: &mut Sink<V>) -> Child<V> {
        Some(Box::new(Parts))
    }
}

/// The root element's children.
struct Parts;

impl<V: Vocabulary + 'static> Context<Sink<V>> for Parts {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, sink: &mut Sink<V>) -> Child<V> {
        let element = qualified(name);
        match element.as_str() {
            "office:automatic-styles" => Some(Box::new(Automatic)),
            "office:styles" | "office:master-styles" => Some(Box::new(Common)),
            "office:meta" | "office:settings" | "office:font-face-decls" => None,
            "office:body" if sink.embedded => Some(Subtree::fact(
                sink,
                "an embedded document".to_owned(),
                element,
                attrs,
            )),
            "office:body" => Some(Box::new(Walk { element })),
            _ => Some(Subtree::fact(sink, element.clone(), element, attrs)),
        }
    }
}

/// `office:automatic-styles`: each child is kept under its name.
struct Automatic;

impl<V: Vocabulary + 'static> Context<Sink<V>> for Automatic {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, sink: &mut Sink<V>) -> Child<V> {
        let called = attrs.get(Ns::Style, "name").unwrap_or_default().to_owned();
        sink.building.push(Building {
            path: Vec::new(),
            entries: Vec::new(),
        });
        // The styles it names may be declared after it, so what they say is looked up when it is.
        let element = qualified(name);
        let mut entries: Vec<Entry> = attrs
            .iter()
            .map(|(name, value)| (format!("@{}", qualified(name)), value.to_owned()))
            .filter(|(attribute, value)| match attribute.as_str() {
                "@style:name" | "@style:family" => false,
                "@style:parent-style-name" => value != "Default",
                _ => true,
            })
            .collect();
        entries.sort();
        if let Some(building) = sink.building.last_mut() {
            building.entries = entries;
        }
        Some(Box::new(Subtree {
            goal: Goal::Style {
                called,
                family: element,
            },
        }))
    }
}

/// `office:styles` and `office:master-styles`: each child is unread, under the name it has.
struct Common;

impl<V: Vocabulary + 'static> Context<Sink<V>> for Common {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, sink: &mut Sink<V>) -> Child<V> {
        let own_name = || {
            let mut names = attrs.iter();
            let own = names.find(|(name, _)| name.local == "name");
            own.map(|(_, value)| value)
        };
        let called = attrs.get(Ns::Style, "display-name").or_else(own_name);
        let named = match (called, attrs.get(Ns::Style, "family")) {
            (Some(called), _) => format!("the style {called}"),
            (None, Some(family)) => format!("the default {family} style"),
            (None, None) => qualified(name),
        };
        Some(Subtree::fact(sink, named, qualified(name), attrs))
    }
}

/// An element of the body the model reads something of.
struct Walk {
    element: String,
}

impl<V: Vocabulary + 'static> Context<Sink<V>> for Walk {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, sink: &mut Sink<V>) -> Child<V> {
        let element = qualified(name);
        let attribute = |wanted: &str| {
            attrs
                .iter()
                .find(|(name, _)| qualified(name) == wanted)
                .map(|(_, value)| value.to_owned())
        };
        let read = sink.vocabulary.open(&element, &attribute);
        let place = |sink: &Sink<V>, what: &str| {
            let place = sink.vocabulary.place();
            if place.is_empty() {
                what.to_owned()
            } else {
                format!("{place}: {what}")
            }
        };
        match read {
            Read::Whole => return None,
            Read::None => {
                let named = place(sink, &element);
                return Some(Subtree::fact(sink, named, element, attrs));
            }
            Read::Inside => {
                let (named, count) = (place(sink, &element), sink.vocabulary.count());
                sink.add(named, String::new(), count);
            }
            Read::Itself => {}
        }
        for (name, value) in attrs.iter() {
            let attribute = qualified(name);
            if editing_only(&attribute) {
                continue;
            }
            let count = sink.vocabulary.count();
            match sink.vocabulary.attribute(&element, &attribute) {
                Read::Whole => {}
                Read::Itself | Read::Inside => {
                    let style = (refers(&attribute))
                        .then(|| expanded(sink.scopes.last()?, value, 4))
                        .flatten();
                    let Some(entries) = style else {
                        if value != "Default" && !sink.vocabulary.property(&attribute, value) {
                            let named = place(sink, &format!("the style {value}"));
                            sink.add(named, attribute, count);
                        }
                        continue;
                    };
                    for (path, value) in entries {
                        if !value.is_empty() && !sink.vocabulary.property(&path, &value) {
                            let what = path.rsplit(['@', '/']).next().unwrap_or(&path);
                            let named = place(sink, &format!("{what}=\"{}\"", short(&value)));
                            sink.add(named, format!("{attribute} {path} {value}"), count);
                        }
                    }
                }
                Read::None => {
                    let said = sink.value(&attribute, value);
                    let named = place(sink, &format!("{attribute}=\"{}\"", short(value)));
                    sink.add(named, format!("{element} {said}"), count);
                }
            }
        }
        Some(Box::new(Walk { element }))
    }

    fn end(&mut self, sink: &mut Sink<V>) {
        if self.element != "office:body" {
            sink.vocabulary.close(&self.element);
        }
    }
}

/// The start of a long value, for a person.
fn short(value: &str) -> String {
    let mut out: String = value.chars().take(40).collect();
    if out.len() < value.len() {
        out.push('…');
    }
    out
}

/// The single element a [`Spelling::fragment`] is asked about.
struct Fragment;

impl<V: Vocabulary + 'static> Context<Sink<V>> for Fragment {
    fn start_child(&mut self, _: &Name, _: &Attrs, _: &mut Sink<V>) -> Child<V> {
        Some(Box::new(FragmentChild))
    }
}

struct FragmentChild;

impl<V: Vocabulary + 'static> Context<Sink<V>> for FragmentChild {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, sink: &mut Sink<V>) -> Child<V> {
        Some(Subtree::fact(sink, String::new(), qualified(name), attrs))
    }
}

/// What becomes of an element taken whole.
enum Goal {
    /// Part of the one around it.
    Within,
    /// Something the model does not read.
    Fact { named: String, count: i64 },
    /// An automatic style.
    Style { called: String, family: String },
    /// `office:document` inside another: its automatic styles are its own.
    Document,
    /// Its automatic styles.
    Styles,
}

struct Subtree {
    goal: Goal,
}

impl Subtree {
    fn fact<V: Vocabulary + 'static>(
        sink: &mut Sink<V>,
        named: String,
        element: String,
        attrs: &Attrs,
    ) -> Box<dyn Context<Sink<V>>> {
        let count = sink.vocabulary.count();
        sink.building.push(Building {
            path: Vec::new(),
            entries: Vec::new(),
        });
        sink.enter(element, attrs);
        Box::new(Subtree {
            goal: Goal::Fact { named, count },
        })
    }
}

impl<V: Vocabulary + 'static> Context<Sink<V>> for Subtree {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, sink: &mut Sink<V>) -> Child<V> {
        let element = qualified(name);
        if matches!(self.goal, Goal::Styles) {
            return Context::<Sink<V>>::start_child(&mut Automatic, name, attrs, sink);
        }
        if (sink.beside)(&element) {
            return None;
        }
        let goal = match element.as_str() {
            "office:document" => {
                sink.scopes.push(Scope::new());
                Goal::Document
            }
            "office:automatic-styles" => {
                return Some(Box::new(Subtree { goal: Goal::Styles }));
            }
            "office:meta" | "office:settings" | "office:font-face-decls" => return None,
            _ => Goal::Within,
        };
        sink.enter(element, attrs);
        Some(Box::new(Subtree { goal }))
    }

    fn text(&mut self, text: &str, sink: &mut Sink<V>) {
        let text = text.trim();
        if text.is_empty() || matches!(self.goal, Goal::Styles) {
            return;
        }
        let text = if text.len() > 400 {
            digest(text.split_whitespace().collect::<String>().as_bytes())
        } else {
            text.to_owned()
        };
        if let Some(building) = sink.building.last_mut() {
            building
                .entries
                .push((format!("{}#", building.path.join("/")), text));
        }
    }

    fn end(&mut self, sink: &mut Sink<V>) {
        if matches!(self.goal, Goal::Document) {
            sink.scopes.pop();
        }
        match &mut self.goal {
            Goal::Within | Goal::Document => {
                if let Some(building) = sink.building.last_mut() {
                    building.path.pop();
                }
            }
            Goal::Fact { named, count } => {
                if let Some(built) = sink.building.pop() {
                    let said = spelled(&built.entries);
                    let (named, count) = (std::mem::take(named), *count);
                    sink.add(named, said, count);
                }
            }
            Goal::Style { called, family } => {
                if let Some(built) = sink.building.pop()
                    && let Some(scope) = sink.scopes.last_mut()
                {
                    // Two families may each have a style of one name.
                    let entries = scope.entry(std::mem::take(called)).or_default();
                    entries.push((format!("<{family}>"), String::new()));
                    entries.extend(built.entries);
                }
            }
            Goal::Styles => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: &str = "<office:document \
        xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
        xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
        xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
        xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\">";

    /// Reads a `text:block`, its style's colour and nothing else.
    struct Blocks;

    impl Vocabulary for Blocks {
        fn open(&mut self, element: &str, _: &dyn Fn(&str) -> Option<String>) -> Read {
            match element {
                "office:text" | "text:block" => Read::Itself,
                "text:group" => Read::Inside,
                "text:known" => Read::Whole,
                _ => Read::None,
            }
        }
        fn close(&mut self, _: &str) {}
        fn attribute(&self, _: &str, attribute: &str) -> Read {
            match attribute {
                "text:style-name" => Read::Itself,
                _ => Read::None,
            }
        }
        fn property(&self, path: &str, _: &str) -> bool {
            path.ends_with("@fo:color")
        }
        fn part(&self, _: &str) -> bool {
            false
        }
        fn place(&self) -> String {
            "here".to_owned()
        }
        fn count(&self) -> i64 {
            1
        }
    }

    fn file(styles: &str, body: &str) -> String {
        format!(
            "{OPEN}<office:automatic-styles>{styles}</office:automatic-styles>\
             <office:body><office:text>{body}</office:text></office:body></office:document>"
        )
    }

    fn unread(styles: &str, body: &str) -> Unread {
        Unread::of(file(styles, body).as_bytes(), Blocks).unwrap()
    }

    fn style(name: &str, says: &str) -> String {
        format!(
            "<style:style style:name=\"{name}\" style:family=\"text\">\
             <style:text-properties {says}/></style:style>"
        )
    }

    #[test]
    fn a_style_is_what_it_says_whatever_it_is_called() {
        let body = |name: &str| format!("<text:block text:style-name=\"{name}\"/>");
        let one = unread(&style("T1", "fo:color=\"#ff0000\""), &body("T1"));
        assert_eq!(one, Unread::default(), "what the model reads");
        let spaced = "fo:color=\"#ff0000\" fo:letter-spacing=\"1pt\"";
        let a = unread(&style("T1", spaced), &body("T1"));
        let b = unread(&style("T7", spaced), &body("T7"));
        assert_eq!(a, b);
        assert_eq!(
            a.named().into_iter().collect::<Vec<_>>(),
            ["here: fo:letter-spacing=\"1pt\""]
        );
        assert!(a.beyond(&one).within(&b.beyond(&one)));
        assert!(!a.beyond(&one).within(&Unread::default()));
    }

    #[test]
    fn what_is_not_read_is_counted_and_what_is_inside_is_looked_at() {
        let one = unread("", "<text:group><text:odd>a</text:odd></text:group>");
        assert_eq!(
            one.named().into_iter().collect::<Vec<_>>(),
            ["here: text:group", "here: text:odd"]
        );
        let two = unread("", "<text:group><text:odd>b</text:odd></text:group>");
        assert_eq!(
            two.beyond(&one).named().into_iter().collect::<Vec<_>>(),
            ["here: text:odd"]
        );
        let twice = unread("", "<text:odd/><text:odd/>");
        assert_ne!(twice, unread("", "<text:odd/>"));
        assert_eq!(
            unread("", "<text:known><text:odd/></text:known>"),
            Unread::default()
        );
    }

    #[test]
    fn a_common_style_is_unread_under_its_name() {
        let with = |color: &str| {
            let file = format!(
                "{OPEN}<office:styles><style:style style:name=\"Quote\" style:family=\"text\">\
                 <style:text-properties fo:color=\"{color}\"/></style:style></office:styles>\
                 </office:document>"
            );
            Unread::of(file.as_bytes(), Blocks).unwrap()
        };
        let delta = with("#000000").beyond(&with("#ffffff"));
        assert_eq!(
            delta.named().into_iter().collect::<Vec<_>>(),
            ["the style Quote"]
        );
    }

    #[test]
    fn a_projections_comments_are_unread() {
        let file = "// why\ncell A1 \"http://a // b\" // note\ncell A2 1\n";
        let unread = Unread::of(file.as_bytes(), Blocks).unwrap();
        assert_eq!(
            unread.named().into_iter().collect::<Vec<_>>(),
            ["the comment // note", "the comment // why"]
        );
    }

    #[test]
    fn a_fragment_says_what_its_styles_say() {
        let of = |name: &str| {
            let file = file(&style(name, "fo:color=\"#ff0000\""), "");
            let spelling = Spelling::of(file.as_bytes()).unwrap();
            assert!(spelling.style(name).unwrap().contains("#ff0000"));
            assert_eq!(spelling.style("Other"), None);
            let xml = format!(
                "<text:odd text:style-name=\"{name}\" text:id=\"{name}\"><text:in>x</text:in></text:odd>"
            );
            spelling.fragment(&xml, |name| matches!(name, "text:id" | "text:in"))
        };
        assert!(of("T1").unwrap().contains("#ff0000"));
        assert_eq!(of("T1"), of("T2"));
    }

    /// Says where it is by what is open, how many by `text:times`, and reads a `text:maybe` whose
    /// kind is known.
    #[derive(Default)]
    struct Paths {
        open: Vec<String>,
        count: i64,
    }

    impl Vocabulary for Paths {
        fn open(&mut self, element: &str, attribute: &dyn Fn(&str) -> Option<String>) -> Read {
            let times = attribute("text:times").and_then(|n| n.parse().ok());
            self.count = times.unwrap_or(1);
            if element == "text:maybe" && attribute("text:kind").as_deref() == Some("known") {
                return Read::Whole;
            }
            let read = Blocks.open(element, attribute);
            if matches!(read, Read::Itself | Read::Inside) {
                self.open.push(element.to_owned());
            }
            read
        }
        fn close(&mut self, element: &str) {
            assert_eq!(self.open.pop().as_deref(), Some(element));
        }
        fn attribute(&self, element: &str, attribute: &str) -> Read {
            match attribute {
                "text:times" => Read::Whole,
                _ => Blocks.attribute(element, attribute),
            }
        }
        fn property(&self, path: &str, value: &str) -> bool {
            Blocks.property(path, value)
        }
        fn part(&self, name: &str) -> bool {
            name == "Pictures/known.png"
        }
        fn place(&self) -> String {
            self.open.join(" ")
        }
        fn count(&self) -> i64 {
            self.count
        }
    }

    fn names(unread: &Unread) -> Vec<String> {
        unread.named().into_iter().collect()
    }

    fn walked(styles: &str, body: &str) -> Unread {
        Unread::of(file(styles, body).as_bytes(), Paths::default()).unwrap()
    }

    #[test]
    fn a_thing_is_named_by_where_it_is_and_counted() {
        let two = "<text:block><text:odd/></text:block><text:block text:times=\"3\" text:a=\"b\"/>";
        let found = walked("", two);
        assert_eq!(
            names(&found),
            [
                "office:text text:block: text:a=\"b\"",
                "office:text text:block: text:odd"
            ]
        );
        assert_eq!(found.0.values().copied().collect::<Vec<_>>(), [3, 1]);
        let more = walked("", "<text:odd/><text:odd/>").beyond(&walked("", "<text:odd/>"));
        assert_eq!(more.0.values().copied().collect::<Vec<_>>(), [1]);

        let kind = |kind: &str| {
            walked(
                "",
                &format!("<text:maybe text:a=\"x\" text:kind=\"{kind}\"/>"),
            )
        };
        assert_eq!(kind("known"), Unread::default());
        assert_eq!(names(&kind("new")), ["office:text: text:maybe"]);
    }

    #[test]
    fn a_long_value_is_named_by_its_start() {
        let named = |value: &str| names(&walked("", &format!("<text:block text:a=\"{value}\"/>")));
        let whole = "ä".repeat(40);
        assert_eq!(
            named(&whole),
            [format!("office:text text:block: text:a=\"{whole}\"")]
        );
        assert_eq!(
            named(&format!("{whole}b")),
            [format!("office:text text:block: text:a=\"{whole}…\"")]
        );
        assert_ne!(
            walked("", &format!("<text:block text:a=\"{whole}b\"/>")),
            walked("", &format!("<text:block text:a=\"{whole}c\"/>"))
        );
    }

    #[test]
    fn what_every_save_makes_anew_is_no_difference() {
        let with = |id: &str| {
            let xml = "xml:id";
            walked(
                "",
                &format!("<text:block {xml}=\"{id}\"/><text:odd {xml}=\"{id}\"/>"),
            )
        };
        assert_eq!(with("a"), with("b"));
        assert_eq!(names(&with("a")), ["office:text: text:odd"]);
        let skipped = "<office:meta><text:odd/></office:meta><office:settings><text:odd/>\
                       </office:settings><office:font-face-decls><text:odd/></office:font-face-decls>";
        let top = file("", "").replace("<office:body>", &format!("{skipped}<office:body>"));
        assert_eq!(
            Unread::of(top.as_bytes(), Blocks).unwrap(),
            Unread::default()
        );
        assert_eq!(
            walked("", &format!("<text:odd>{skipped}</text:odd>")),
            walked("", "<text:odd/>")
        );
    }

    #[test]
    fn a_style_named_is_what_it_says_and_nothing_else_is() {
        let block = |name: &str| format!("<text:block text:style-name=\"{name}\"/>");
        assert_eq!(walked("", &block("Default")), Unread::default());
        assert_eq!(
            names(&walked("", &block("Quote"))),
            ["office:text text:block: the style Quote"]
        );
        let child = |parent: &str| {
            let style = format!(
                "<style:style style:name=\"T1\" style:family=\"text\" \
                 style:parent-style-name=\"{parent}\"/>"
            );
            walked(&style, &block("T1"))
        };
        assert_eq!(child("Default"), Unread::default());
        assert_eq!(
            names(&child("Quote")),
            ["office:text text:block: style:parent-style-name=\"Quote\""]
        );

        // Only a reference stands for the style: a label that happens to be its name does not.
        let odd = |attribute: &str, name: &str| {
            let style = style(name, "fo:color=\"#ff0000\"");
            walked(&style, &format!("<text:odd text:{attribute}=\"{name}\"/>"))
        };
        assert_eq!(odd("style-name", "T1"), odd("style-name", "T2"));
        assert_ne!(odd("label", "T1"), odd("label", "T2"));
    }

    #[test]
    fn a_style_a_style_names_is_spelled_out_as_well() {
        let data = |outer: &str, inner: &str, color: &str| {
            let styles = format!(
                "<style:style style:name=\"{outer}\" style:family=\"text\" \
                 style:data-style-name=\"{inner}\"/>{}",
                style(inner, &format!("fo:color=\"{color}\""))
            );
            walked(&styles, &format!("<text:odd text:style-name=\"{outer}\"/>"))
        };
        assert_eq!(data("a", "b", "#000000"), data("c", "d", "#000000"));
        assert_ne!(data("a", "b", "#000000"), data("a", "b", "#ffffff"));

        // Two that name each other come to an end.
        let round = "<style:style style:name=\"a\" style:parent-style-name=\"b\"/>\
                     <style:style style:name=\"b\" style:parent-style-name=\"a\"/>";
        assert_eq!(
            names(&walked(round, "<text:odd text:style-name=\"a\"/>")),
            ["office:text: text:odd"]
        );
    }

    #[test]
    fn a_document_inside_has_styles_of_its_own() {
        let inside = |name: &str, color: &str| {
            let inner = file(&style(name, &format!("fo:color=\"{color}\"")), "");
            let body = format!("<text:odd text:style-name=\"{name}\"/>");
            let inner = inner.replace("<office:text>", &format!("<office:text>{body}"));
            let after = "<text:odd text:style-name=\"T1\"/>";
            walked(
                &style("T1", "fo:color=\"#00ff00\""),
                &format!("<text:odd>{inner}</text:odd>{after}"),
            )
        };
        assert_eq!(inside("T1", "#000000"), inside("T9", "#000000"));
        assert_ne!(inside("T1", "#000000"), inside("T1", "#ffffff"));
        // What follows it is back among the styles of the one around it.
        let said = format!("{:?}", inside("T1", "#000000"));
        assert_eq!(said.matches("#00ff00").count(), 1, "{said}");
        assert_eq!(said.matches("#000000").count(), 1, "{said}");
    }

    #[test]
    fn long_text_is_told_apart_and_not_kept() {
        let odd = |text: &str| walked("", &format!("<text:odd>{text}</text:odd>"));
        let said = |text: &str| format!("{:?}", odd(text));
        let kept = "a".repeat(400);
        assert!(said(&kept).contains(&kept));
        let long = "a".repeat(401);
        assert!(!said(&long).contains(&kept));
        assert_ne!(odd(&long), odd(&format!("{}b", "a".repeat(400))));
        assert_eq!(odd(&long), odd(&format!("\n  {long}\n")));
        assert_eq!(odd(" "), odd(""));
    }

    #[test]
    fn a_comment_starts_outside_a_string() {
        assert_eq!(comment("cell 1 // why  "), Some("// why"));
        for none in ["cell 1", "\"http://a\"", r#""a \" // b""#, "1 / 2"] {
            assert_eq!(comment(none), None, "{none}");
        }
        assert_eq!(comment(r#""a \" b" // c"#), Some("// c"));
        assert_eq!(comment(r#""a \\" // c"#), Some("// c"));
        assert_eq!(comment(r#"a \" // b"#), None, "no escape outside a string");
    }

    fn package(entries: &[(&str, &str)]) -> Vec<u8> {
        use std::io::Write as _;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let plain = zip::write::SimpleFileOptions::default();
        let mimetype = [("mimetype", "application/vnd.oasis.opendocument.text")];
        for (name, says) in mimetype.iter().chain(entries) {
            zip.start_file(*name, plain).unwrap();
            zip.write_all(says.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_packages_entries_are_unread_but_for_what_is_kept_elsewhere() {
        let of = |entries: &[(&str, &str)]| {
            let content = file("", "<text:odd/>");
            let mut all = vec![("content.xml", content.as_str())];
            all.extend(entries);
            Unread::of(&package(&all), Paths::default()).unwrap()
        };
        let plain = of(&[]);
        assert_eq!(names(&plain), ["office:text: text:odd"]);
        for carried in [
            "meta.xml",
            "settings.xml",
            "manifest.rdf",
            "layout-cache",
            "Object 1/styles.xml",
            "Object 1/meta.xml",
            "Object 1/settings.xml",
            "META-INF/manifest.xml",
            "Thumbnails/thumbnail.png",
            "Configurations2/menubar/menu.xml",
            "ObjectReplacements/Object 1",
            "Pictures/known.png",
        ] {
            assert_eq!(of(&[(carried, "anything")]), plain, "{carried}");
        }
        let picture = |says: &str| of(&[("Pictures/a.png", says)]);
        assert_eq!(
            names(&picture("one")),
            ["office:text: text:odd", "the file Pictures/a.png"]
        );
        assert_ne!(picture("one"), picture("two"));

        let styles = file("", "").replace(
            "<office:automatic-styles>",
            "<office:styles><style:style style:name=\"Quote\" style:family=\"text\"/></office:styles>\
             <office:automatic-styles>",
        );
        assert_eq!(
            names(&of(&[("styles.xml", &styles)])),
            ["office:text: text:odd", "the style Quote"]
        );
    }

    #[test]
    fn an_embedded_document_is_unread_whole_and_wherever_it_is_kept() {
        let with = |folder: &str, body: &str| {
            let content = file("", &format!("<text:odd xlink:href=\"./{folder}\"/>")).replacen(
                "<office:document ",
                "<office:document xmlns:xlink=\"http://www.w3.org/1999/xlink\" ",
                1,
            );
            let inner = file("", body);
            let place = format!("{folder}/content.xml");
            let entries = [("content.xml", content.as_str()), (&place, &inner)];
            Unread::of(&package(&entries), Paths::default()).unwrap()
        };
        let one = with("Object 1", "<text:block/>");
        assert_eq!(
            names(&one),
            ["an embedded document", "office:text: text:odd"]
        );
        assert_eq!(one, with("Object 2", "<text:block/>"));
        assert_ne!(one, with("Object 1", "<text:block>b</text:block>"));
        // Any other address is what it says.
        assert_ne!(with("Annex 1", ""), with("Annex 2", ""));
    }

    #[test]
    fn a_byte_order_mark_makes_no_projection_of_a_flat_file() {
        let plain = file("", "<text:odd/>");
        let marked = format!("\u{feff}{plain}");
        let of = |file: &str| Unread::of(file.as_bytes(), Paths::default()).unwrap();
        assert_eq!(of(&marked), of(&plain));
    }
}
