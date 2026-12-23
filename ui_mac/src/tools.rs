// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The toolbar, as data — portable, held to the menu bar by its tests (`doc/native-chrome.md`
//! §4.2): the verbs people reach for in a long session (Insert, Sort, Filter, Zoom) and the
//! selection's properties. A Mac user may hide or rearrange the toolbar, so **every item has a
//! menu twin**: each button, pull-down row, segment and pop-up row is a [`Command`] a menu item
//! also sends, and a colour well's twin is the colour submenu. `toolbar.rs` builds from this
//! alone, so a control without a twin fails a test.

use grind_core::DocumentKind;
use grind_sheet::format::Preset;
use grind_text::markdown::Emphasis;

use grind_sheet::ChartKind;

use crate::menu::{Align, Block, Command, Item, Menu, Role, command};

/// One segment of a segmented control: an SF Symbol, a label for when the symbol is missing
/// or for VoiceOver, and the command it sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub symbol: &'static str,
    pub label: &'static str,
    pub command: Command,
}

/// One toolbar item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// A button sending one command down the responder chain, as its menu twin does.
    Button {
        id: &'static str,
        label: &'static str,
        symbol: &'static str,
        command: Command,
    },
    /// A pull-down of menu rows, each built as its menu-bar twin is.
    Pull {
        id: &'static str,
        label: &'static str,
        symbol: &'static str,
        menu: &'static Menu,
    },
    /// Toggles side by side, each on or off by itself — the emphases, the alignments.
    Segments {
        id: &'static str,
        label: &'static str,
        segments: &'static [Segment],
        /// Whether a segment stays pressed while what it sends is true of the selection.
        toggles: bool,
    },
    /// A pop-up whose rows are commands, showing the one the selection already is.
    PopUp {
        id: &'static str,
        label: &'static str,
        rows: &'static [(&'static str, Command)],
    },
    /// A checkbox, ticked while what it sends is true of the selection.
    Check {
        id: &'static str,
        label: &'static str,
        command: Command,
    },
    /// A colour well opening the system colour panel: the text's colour, or the fill's.
    Well {
        id: &'static str,
        label: &'static str,
        background: bool,
    },
}

const fn segment(symbol: &'static str, label: &'static str, command: Command) -> Segment {
    Segment {
        symbol,
        label,
        command,
    }
}

const EMPHASIS: Tool = Tool::Segments {
    id: "emphasis",
    label: "Style",
    segments: &[
        segment("bold", "Bold", Command::Mark(Emphasis::Bold)),
        segment("italic", "Italic", Command::Mark(Emphasis::Italic)),
        segment("underline", "Underline", Command::Mark(Emphasis::Underline)),
        segment(
            "strikethrough",
            "Strikethrough",
            Command::Mark(Emphasis::Strike),
        ),
        segment(
            "chevron.left.forwardslash.chevron.right",
            "Code",
            Command::Mark(Emphasis::Code),
        ),
    ],
    toggles: true,
};

const WEIGHT: Tool = Tool::Segments {
    id: "weight",
    label: "Style",
    segments: &[
        segment("bold", "Bold", Command::Mark(Emphasis::Bold)),
        segment("italic", "Italic", Command::Mark(Emphasis::Italic)),
        segment("underline", "Underline", Command::Mark(Emphasis::Underline)),
        segment(
            "strikethrough",
            "Strikethrough",
            Command::Mark(Emphasis::Strike),
        ),
    ],
    toggles: true,
};

const ALIGN: Tool = Tool::Segments {
    id: "align",
    label: "Alignment",
    segments: &[
        segment("text.alignleft", "Align Left", Command::Align(Align::Left)),
        segment("text.aligncenter", "Center", Command::Align(Align::Center)),
        segment(
            "text.alignright",
            "Align Right",
            Command::Align(Align::Right),
        ),
    ],
    toggles: true,
};

const INDENT: Tool = Tool::Segments {
    id: "indent",
    label: "Indent",
    segments: &[
        segment("decrease.indent", "Decrease Indent", Command::Indent(-1)),
        segment("increase.indent", "Increase Indent", Command::Indent(1)),
    ],
    toggles: false,
};

const NUMBER: Tool = Tool::PopUp {
    id: "number",
    label: "Number",
    rows: &[
        ("General", Command::Number(Preset::General)),
        ("Number", Command::Number(Preset::Number)),
        ("Percent", Command::Number(Preset::Percent)),
        ("Currency", Command::Number(Preset::Currency)),
        ("Date", Command::Number(Preset::Date)),
        ("Date and Time", Command::Number(Preset::DateTime)),
        ("Time", Command::Number(Preset::Time)),
        ("Duration", Command::Number(Preset::Duration)),
        ("Fraction", Command::Number(Preset::Fraction)),
        ("Boolean", Command::Number(Preset::Boolean)),
        ("Text", Command::Number(Preset::Text)),
    ],
};

const DECIMALS: Tool = Tool::Segments {
    id: "decimals",
    label: "Decimals",
    segments: &[
        segment("minus", "Decrease Decimals", Command::Decimals(-1)),
        segment("plus", "Increase Decimals", Command::Decimals(1)),
    ],
    toggles: false,
};

const PARAGRAPH: Tool = Tool::PopUp {
    id: "paragraph",
    label: "Paragraph",
    rows: &[
        ("Title", Command::Block(Block::Title)),
        ("Subtitle", Command::Block(Block::Subtitle)),
        ("Body", Command::Block(Block::Body)),
        ("Heading 1", Command::Block(Block::Heading(1))),
        ("Heading 2", Command::Block(Block::Heading(2))),
        ("Heading 3", Command::Block(Block::Heading(3))),
        ("Heading 4", Command::Block(Block::Heading(4))),
        ("Heading 5", Command::Block(Block::Heading(5))),
        ("Heading 6", Command::Block(Block::Heading(6))),
        (
            "Bulleted List",
            Command::Block(Block::List { numbered: false }),
        ),
        (
            "Numbered List",
            Command::Block(Block::List { numbered: true }),
        ),
    ],
};

const TEXT_COLOR: Tool = Tool::Well {
    id: "text-color",
    label: "Text Color",
    background: false,
};

const BACKGROUND: Tool = Tool::Well {
    id: "background",
    label: "Background",
    background: true,
};

const CLEAR: Tool = Tool::Segments {
    id: "clear",
    label: "Clear",
    segments: &[segment(
        "eraser",
        "Clear Formatting",
        Command::ClearFormatting,
    )],
    toggles: false,
};

static INSERTS: Menu = Menu {
    title: "Insert",
    role: Role::Plain,
    items: &[
        command("Insert Rows Above", None, Command::InsertRows),
        command("Insert Rows Below", None, Command::InsertRowsBelow),
        command("Insert Columns Left", None, Command::InsertCols),
        command("Insert Columns Right", None, Command::InsertColsRight),
        Item::Separator,
        command("Chart", None, Command::InsertChart(None)),
        command(
            "Bar Chart",
            None,
            Command::InsertChart(Some(ChartKind::Bar)),
        ),
        command(
            "Line Chart",
            None,
            Command::InsertChart(Some(ChartKind::Line)),
        ),
        command(
            "Pie Chart",
            None,
            Command::InsertChart(Some(ChartKind::Pie)),
        ),
        command(
            "Area Chart",
            None,
            Command::InsertChart(Some(ChartKind::Area)),
        ),
        Item::Separator,
        command("Chart Preview…", None, Command::PreviewChart),
    ],
};

static OBJECTS: Menu = Menu {
    title: "Insert",
    role: Role::Plain,
    items: &[
        command("Table…", None, Command::InsertTable),
        command("Picture…", None, Command::InsertPicture),
        command("Bookmark…", None, Command::InsertBookmark),
        command("Link…", None, Command::Link),
    ],
};

static SORTS: Menu = Menu {
    title: "Sort",
    role: Role::Plain,
    items: &[
        command("Sort Ascending", None, Command::Sort(false)),
        command("Sort Descending", None, Command::Sort(true)),
    ],
};

static ZOOMS: Menu = Menu {
    title: "Zoom",
    role: Role::Plain,
    items: &[
        command("Zoom In", None, Command::Zoom(1)),
        command("Zoom Out", None, Command::Zoom(-1)),
        command("Actual Size", None, Command::Zoom(0)),
    ],
};

const INSERT: Tool = Tool::Pull {
    id: "insert",
    label: "Insert",
    symbol: "plus",
    menu: &INSERTS,
};

const INSERT_OBJECT: Tool = Tool::Pull {
    id: "insert-object",
    label: "Insert",
    symbol: "plus.rectangle",
    menu: &OBJECTS,
};

const SORT: Tool = Tool::Pull {
    id: "sort",
    label: "Sort",
    symbol: "arrow.up.arrow.down",
    menu: &SORTS,
};

const FILTER: Tool = Tool::Button {
    id: "filter",
    label: "Filter",
    symbol: "line.3.horizontal.decrease.circle",
    command: Command::Filter,
};

const INSPECTOR: Tool = Tool::Button {
    id: "inspector",
    label: "Inspector",
    symbol: "sidebar.right",
    command: Command::ShowInspector,
};

const WRAP: Tool = Tool::Check {
    id: "wrap",
    label: "Wrap Text",
    command: Command::Wrap,
};

const GROUP: Tool = Tool::Check {
    id: "group",
    label: "Group Thousands",
    command: Command::Group,
};

const ZOOM: Tool = Tool::Pull {
    id: "zoom",
    label: "Zoom",
    symbol: "plus.magnifyingglass",
    menu: &ZOOMS,
};

/// The spreadsheet's toolbar, left to right: the verbs and the inspector's toggle, then — in
/// the customisation palette — the text's weight, its alignment and indent, its colours, the
/// number it shows, and Clear.
const SHEET: &[Tool] = &[
    INSERT, SORT, FILTER, ZOOM, INSPECTOR, WEIGHT, ALIGN, INDENT, TEXT_COLOR, BACKGROUND, NUMBER,
    DECIMALS, CLEAR,
];

/// The page's: Insert, Zoom and the inspector's toggle, then what a paragraph is, the five
/// emphases, the two colours, and Clear.
const TEXT: &[Tool] = &[
    INSERT_OBJECT,
    ZOOM,
    INSPECTOR,
    PARAGRAPH,
    EMPHASIS,
    TEXT_COLOR,
    BACKGROUND,
    CLEAR,
];

/// Every item a document of `kind` may have on its toolbar, in their order on it.
pub fn tools(kind: DocumentKind) -> &'static [Tool] {
    match kind {
        DocumentKind::Text => TEXT,
        _ => SHEET,
    }
}

/// The top of the inspector: what is selected, in words, and what was found in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heading {
    pub title: String,
    /// A label and its value, a line each.
    pub facts: Vec<(&'static str, String)>,
    /// Whether what is selected has formatting to set — cells and text do, a chart and a picture
    /// do not.
    pub formatted: bool,
}

/// One part of the inspector: a name for its tab, and its controls from top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub tools: &'static [Tool],
}

/// A cell's three tabs — its text, its number, its box — as `doc/native-chrome.md` §4.2 has them.
const SHEET_INSPECTOR: &[Section] = &[
    Section {
        title: "Text",
        tools: &[WEIGHT, ALIGN, INDENT, WRAP, TEXT_COLOR],
    },
    Section {
        title: "Number",
        tools: &[NUMBER, DECIMALS, GROUP],
    },
    Section {
        title: "Cell",
        tools: &[BACKGROUND, CLEAR],
    },
];

/// A page's one: there is one kind of thing to set, so no tabs.
const TEXT_INSPECTOR: &[Section] = &[Section {
    title: "Text",
    tools: &[PARAGRAPH, EMPHASIS, TEXT_COLOR, BACKGROUND, CLEAR],
}];

/// The inspector a document of `kind` gets.
pub fn inspector(kind: DocumentKind) -> &'static [Section] {
    match kind {
        DocumentKind::Text => TEXT_INSPECTOR,
        _ => SHEET_INSPECTOR,
    }
}

/// Every tool a document of `kind` shows anywhere, each once: the toolbar's, then the inspector's
/// own. A control's tag is its place here.
pub fn catalog(kind: DocumentKind) -> Vec<&'static Tool> {
    let mut all: Vec<&'static Tool> = tools(kind).iter().collect();
    for section in inspector(kind) {
        for tool in section.tools {
            if all.iter().all(|seen| seen.id() != tool.id()) {
                all.push(tool);
            }
        }
    }
    all
}

impl Tool {
    pub fn id(&self) -> &'static str {
        match self {
            Tool::Button { id, .. }
            | Tool::Pull { id, .. }
            | Tool::Check { id, .. }
            | Tool::Segments { id, .. }
            | Tool::PopUp { id, .. }
            | Tool::Well { id, .. } => id,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Tool::Button { label, .. }
            | Tool::Pull { label, .. }
            | Tool::Check { label, .. }
            | Tool::Segments { label, .. }
            | Tool::PopUp { label, .. }
            | Tool::Well { label, .. } => label,
        }
    }

    /// Whether a new window's toolbar shows it: the verbs do; the formatting is the inspector's,
    /// and only in the customisation palette here.
    pub fn shown_at_first(&self) -> bool {
        self.is_verb()
    }

    /// A button or a pull-down, sending its command down the responder chain.
    pub fn is_verb(&self) -> bool {
        matches!(self, Tool::Button { .. } | Tool::Pull { .. })
    }

    /// Whether it sits at the toolbar's trailing end, past a flexible space.
    pub fn trails(&self) -> bool {
        self.id() == "inspector"
    }

    /// Every command the item sends.
    #[cfg(test)]
    pub fn commands(&self) -> Vec<Command> {
        match self {
            Tool::Button { command, .. } | Tool::Check { command, .. } => vec![*command],
            Tool::Pull { menu, .. } => menu
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Entry {
                        action: crate::menu::Action::Command(command),
                        ..
                    } => Some(*command),
                    _ => None,
                })
                .collect(),
            Tool::Segments { segments, .. } => segments.iter().map(|s| s.command).collect(),
            Tool::PopUp { rows, .. } => rows.iter().map(|(_, command)| *command).collect(),
            Tool::Well { .. } => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::{Action, Item, MENUS, every_item};
    use std::collections::HashSet;

    fn menu_commands() -> Vec<Command> {
        every_item(MENUS)
            .into_iter()
            .filter_map(|item| match item {
                Item::Entry {
                    action: Action::Command(command),
                    ..
                } => Some(*command),
                _ => None,
            })
            .collect()
    }

    /// Decision 3: a toolbar may be hidden, so nothing may be only on it.
    #[test]
    fn every_toolbar_item_has_a_menu_twin() {
        let menu = menu_commands();
        for kind in [DocumentKind::Spreadsheet, DocumentKind::Text] {
            for tool in catalog(kind) {
                for command in tool.commands() {
                    assert!(menu.contains(&command), "{}: {command:?}", tool.id());
                    assert!(
                        command.applies(kind),
                        "{}: {command:?} on {kind:?}",
                        tool.id()
                    );
                }
                if let Tool::Well { background, .. } = tool {
                    let twin = if *background {
                        Command::Background(Some(0))
                    } else {
                        Command::TextColor(Some(0))
                    };
                    assert!(menu.contains(&twin), "{}", tool.id());
                }
            }
        }
    }

    /// A pop-up's rows are called what their menu twins are called.
    #[test]
    fn a_rows_title_is_its_twins() {
        let titles: Vec<(&str, Command)> = every_item(MENUS)
            .into_iter()
            .filter_map(|item| match item {
                Item::Entry {
                    title,
                    action: Action::Command(command),
                    ..
                } => Some((*title, *command)),
                _ => None,
            })
            .collect();
        for tool in [NUMBER, PARAGRAPH] {
            let Tool::PopUp { rows, .. } = tool else {
                unreachable!()
            };
            for (row, command) in rows {
                assert!(titles.contains(&(*row, *command)), "{row}");
            }
        }
        for tool in [INSERT, INSERT_OBJECT, SORT, ZOOM] {
            let Tool::Pull { menu, .. } = tool else {
                unreachable!()
            };
            for item in menu.items {
                if let Item::Entry {
                    title,
                    action: Action::Command(command),
                    ..
                } = item
                {
                    assert!(titles.contains(&(*title, *command)), "{title}");
                }
            }
        }
    }

    /// Within one toolbar no two items share an identifier, since the toolbar finds an item
    /// by it; across the two, the same item has the same one.
    #[test]
    fn ids_are_unique_within_a_toolbar() {
        for kind in [DocumentKind::Spreadsheet, DocumentKind::Text] {
            let mut seen = HashSet::new();
            for tool in tools(kind) {
                assert!(seen.insert(tool.id()), "{} twice", tool.id());
                assert!(!tool.label().is_empty(), "{} has no label", tool.id());
            }
        }
        let shared = |tools: &[Tool], id| tools.iter().any(|tool| tool.id() == id);
        for id in ["text-color", "background", "clear", "zoom"] {
            assert!(shared(SHEET, id) && shared(TEXT, id), "{id}");
        }
    }

    /// `doc/native-chrome.md` §4.2: a new window's toolbar is the verbs and the inspector's
    /// toggle, last; every formatting control on the palette is also in the inspector.
    #[test]
    fn the_toolbar_holds_the_verbs_and_the_inspector_the_formatting() {
        for kind in [DocumentKind::Spreadsheet, DocumentKind::Text] {
            let shown: Vec<&Tool> = tools(kind)
                .iter()
                .filter(|tool| tool.shown_at_first())
                .collect();
            assert!(shown[0].id().starts_with("insert"), "{shown:?}");
            assert!(shown.iter().all(|tool| tool.is_verb()));
            assert_eq!(shown.iter().filter(|tool| tool.trails()).count(), 1);
            let inspected: Vec<&Tool> = inspector(kind)
                .iter()
                .flat_map(|section| section.tools)
                .collect();
            for tool in tools(kind).iter().filter(|tool| !tool.is_verb()) {
                assert!(inspected.contains(&tool), "{} is not inspected", tool.id());
            }
            assert!(inspected.iter().all(|tool| !tool.is_verb()));
        }
    }

    /// A tab per kind of thing to set, and none when there is only one.
    #[test]
    fn a_cell_has_three_tabs_and_a_page_one() {
        let titles = |kind| -> Vec<&str> { inspector(kind).iter().map(|s| s.title).collect() };
        assert_eq!(
            titles(DocumentKind::Spreadsheet),
            ["Text", "Number", "Cell"]
        );
        assert_eq!(titles(DocumentKind::Text), ["Text"]);
        let ids: Vec<&str> = catalog(DocumentKind::Spreadsheet)
            .iter()
            .map(|tool| tool.id())
            .collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len());
    }
}
