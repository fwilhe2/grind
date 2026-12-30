// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//! `grind text …`: one function per subcommand, each driving [`TextApp`].

use super::{
    Cli, DocumentKind, Failure, Path, Report, Say, TextApp, TextCommand, as_read_report, as_saved,
    at, finish_text, fonts, kebab, lines, lint_options, lint_report, open_text, open_text_checked,
    open_text_to_export, pdf_properties, project_report, read_stdin_if_dash,
    read_text_file_or_stdin, report, rule_list, show_path, spell_language, text_document,
    text_lines,
};
use grind_core::tr;

use super::args::text as verb;
use super::args::{Lines, Side};
use grind_text::table_look::Axis;

/// `--paper`: the ISO 216 A series and nothing else (`doc/pdf-export.md`, decision 7).
pub(super) fn paper(name: &str) -> Result<grind_core::page::PageGeometry, String> {
    grind_core::page::PageGeometry::paper(name).ok_or_else(|| {
        tr!(
            "\"{name}\" is not a paper grind knows: a0 to a10, e.g. a4 or a5-landscape",
            name = name
        )
    })
}

/// Resolve a range of blocks. A **heading** address alone means its whole section, which is
/// what makes `grind text move report.fodt §3.2 §1` mean what a person expects — the extent is
/// computed from outline levels, because the document stores no such container.
fn span(app: &TextApp, address: &str) -> Result<std::ops::Range<usize>, String> {
    if !address.contains(':')
        && let Ok(index) = at(app, address)
        && let Some(section) = app.section(index)
    {
        return Ok(section);
    }
    let range = grind_text::loc::parse_range(address).map_err(|e| e.to_string())?;
    app.resolve_range(&range).map_err(|e| e.to_string())
}

/// The blocks an address names, where a heading is that block alone and not its section.
fn cells(app: &TextApp, address: &str) -> Result<std::ops::Range<usize>, String> {
    if address.contains(':') {
        return span(app, address);
    }
    let block = at(app, address)?;
    Ok(block..block + 1)
}

/// Resolve one address to a caret — a block *and* an offset within it, which is what `p3+12`
/// names and what the caret-level verbs take.
fn caret_at(app: &TextApp, address: &str) -> Result<grind_text::Caret, String> {
    let loc = grind_text::loc::parse(address).map_err(|e| e.to_string())?;
    app.resolve_caret(&loc).map_err(|e| e.to_string())
}

/// Run `verb` in the text `address` is in, with the address inside it: the body, or a footnote's
/// or endnote's text when the address is its mark's, a slash and a place in the note
/// (`p3+12/p1+4`), one undo step whatever `verb` does there.
fn in_text<T>(
    app: &TextApp,
    address: &str,
    verb: impl FnOnce(&TextApp, &str) -> Result<T, String>,
) -> Result<T, String> {
    let Some((mark, inner)) = address.split_once('/') else {
        return verb(app, address);
    };
    let mark = caret_at(app, mark)?;
    let mut failed = None;
    app.in_note(mark, |note| {
        verb(note, inner).map_err(|e| {
            failed = Some(e);
            grind_text::Error::Refused(String::new())
        })
    })
    .map_err(|e| failed.take().unwrap_or_else(|| e.to_string()))
}

/// Resolve a range of **characters**, as `erase` takes it.
///
/// Deliberately not [`span`]: there, a bare heading address means the heading's whole *section*,
/// because the verbs that take one relocate and delete structure. `erase` removes characters,
/// so a bare address there means that one block's text and a heading is not special. Two verbs
/// spelled the same and meaning different things would be worse than two functions.
fn caret_span(
    app: &TextApp,
    address: &str,
) -> Result<(grind_text::Caret, grind_text::Caret), String> {
    let range = grind_text::loc::parse_range(address).map_err(|e| e.to_string())?;
    app.resolve_caret_range(&range).map_err(|e| e.to_string())
}

/// One block's text with its bookmark anchors written in — what `text view --names` prints,
/// and `doc/view-modes.md` §3.6's whole point: a bookmark contributes no characters, so
/// nothing a reader sees says it is there.
///
/// `‹name›` at the offset it anchors to, inserted from the end backwards so that inserting
/// one does not move the next one's offset. The brackets are the marker rather than a
/// colour, because this has to work down a pipe.
fn with_marks(text: &str, marks: &[(usize, String)]) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    for (at, name) in marks.iter().rev() {
        let at = (*at).min(chars.len());
        let mark: Vec<char> = format!("\u{2039}{name}\u{203a}").chars().collect();
        chars.splice(at..at, mark);
    }
    chars.into_iter().collect()
}

/// One block's text, broken into lines at `width` — what `view --width` prints.
///
/// The CLI measures one unit per character (`grind_text::Fixed`), so a width of 72 is 72
/// characters. Good enough to be useful and honest about what it is: a terminal shell wants
/// `unicode-width` for CJK and combining marks, and implements `Metrics` itself.
fn wrapped(app: &TextApp, index: usize, width: u32) -> Result<Vec<String>, String> {
    let text: Vec<char> = app
        .input_text(index)
        .map_err(|e| e.to_string())?
        .chars()
        .collect();
    let layout = app
        .layout_block(index, width as f32, &grind_text::Fixed)
        .map_err(|e| e.to_string())?;
    Ok(layout
        .lines()
        .iter()
        // A trailing space or newline is *on* the line it ended, which is right for a caret and
        // wrong for printing, so the printer trims what the model deliberately keeps.
        .map(|line| text[line.start..line.end].iter().collect::<String>())
        .map(|line| line.trim_end().to_owned())
        .collect())
}

/// The block kind the flags describe. None means a paragraph.
fn kind_of(
    heading: Option<u32>,
    list: Option<u32>,
    numbered: bool,
) -> Result<grind_text::BlockKind, String> {
    match (heading, list) {
        (Some(0), _) => Err(tr!("headings start at level 1").to_owned()),
        (Some(level), _) => Ok(grind_text::BlockKind::Heading { level }),
        (_, Some(0)) => Err(tr!("list items start at depth 1").to_owned()),
        (_, Some(depth)) => Ok(grind_text::BlockKind::ListItem { depth, numbered }),
        (None, None) => Ok(grind_text::BlockKind::Paragraph),
    }
}

pub(super) fn run_text(command: &TextCommand, cli: &Cli) -> Result<Report, Failure> {
    match command {
        TextCommand::Import(args) => run_import(args, cli),
        TextCommand::New(args) => run_new(args, cli),
        TextCommand::View(args) => run_view(args),
        TextCommand::Caret(args) => run_caret(args),
        TextCommand::Get(args) => run_get(args),
        TextCommand::Set(args) => run_set(args, cli),
        TextCommand::Type(args) => run_type(args, cli),
        TextCommand::Image(args) => run_image(args, cli),
        TextCommand::Erase(args) => run_erase(args, cli),
        TextCommand::Split(args) => run_split(args, cli),
        TextCommand::Break(args) => run_break(args, cli),
        TextCommand::PageSetup(args) => run_page_setup(args, cli),
        TextCommand::Join(args) => run_join(args, cli),
        TextCommand::Insert(args) => run_insert(args, cli),
        TextCommand::Alt(args) => run_alt(args, cli),
        TextCommand::ResizeImage(args) => run_resize_image(args, cli),
        TextCommand::MoveImage(args) => run_move_image(args, cli),
        TextCommand::ImportMd(args) => run_import_md(args, cli),
        TextCommand::ExportPdf(args) => run_export_pdf(args, cli),
        TextCommand::Pages(args) => run_pages(args),
        TextCommand::Locate(args) => run_locate(args),
        TextCommand::Hit(args) => run_hit(args),
        TextCommand::Preview(args) => run_preview(args),
        TextCommand::ExportMd(args) => run_export_md(args, cli),
        TextCommand::Table(args) => run_table(args, cli),
        TextCommand::TableHeader(args) => run_table_header(args, cli),
        TextCommand::TableWidth(args) => run_table_width(args, cli),
        TextCommand::TableMerge(args) => run_table_merge(args, cli),
        TextCommand::TableInsert(args) => run_table_insert(args, cli),
        TextCommand::TableDelete(args) => run_table_delete(args, cli),
        TextCommand::Project(args) => run_project(args),
        TextCommand::Lint(args) => run_lint(args),
        TextCommand::Delete(args) => run_delete(args, cli),
        TextCommand::Move(args) => run_move(args, cli),
        TextCommand::Style(args) => run_style(args, cli),
        TextCommand::Kind(args) => run_kind(args, cli),
        TextCommand::List(args) => run_list(args, cli),
        TextCommand::Note(args) => run_note(args, cli),
        TextCommand::Notes(args) => run_notes(args),
        TextCommand::Outline(args) => run_outline(args),
        TextCommand::Format(args) => run_format(args, cli),
        TextCommand::Inspect(args) => run_inspect(args),
        TextCommand::Link(args) => run_link(args, cli),
        TextCommand::Formatting(args) => run_formatting(args),
        TextCommand::Find(args) => run_find(args),
        TextCommand::Replace(args) => run_replace(args, cli),
        TextCommand::Spell(args) => run_spell(args),
        TextCommand::Grammar(args) => run_grammar(args),
        TextCommand::Correct(args) => run_correct(args, cli),
        TextCommand::Name(args) => run_name(args, cli),
        TextCommand::Contents(args) => run_contents(args, cli),
        TextCommand::Words(args) => run_words(args),
    }
}

fn run_import(args: &verb::Import, cli: &Cli) -> Result<Report, Failure> {
    let verb::Import {
        input,
        output,
        force,
        strict,
    } = args;
    if output.exists() && !force {
        return Err(tr!("{file} exists; pass --force", file = output.display()).into());
    }
    let (document, report) = grind_docx::import_file(input).map_err(|e| e.to_string())?;
    let refused = *strict && !report.lossless();
    if !cli.dry_run && !refused {
        // The import is already an ODF document — `grind_docx::convert` wrote it flat,
        // and this is that document read back — so writing it in the form the name asks
        // for is an ordinary save of an untouched document: the flat bytes as they are,
        // a package moved across by `odf::forms`, or a projection.
        let form = grind_text::Form::from_path(output, crate::in_doubt());
        let bytes = grind_text::write_bytes(&document, form).map_err(|e| e.to_string())?;
        crate::write::bytes(output, as_saved(bytes)?)?;
    }
    Ok(Report::TextImport(Box::new(report::TextImportReport::new(
        &show_path(input),
        &show_path(output),
        &document,
        &report,
        !cli.dry_run && !refused,
        *strict,
    ))))
}

fn run_new(args: &verb::New, cli: &Cli) -> Result<Report, Failure> {
    let verb::New { file, force, from } = args;
    if file.exists() && !force {
        return Err(tr!("{file} exists; pass --force", file = file.display()).into());
    }
    let app = TextApp::new();
    if let Some(starter) = from {
        app.open_bytes(starter.name, &starter.document(None)?)
            .say()?;
    }
    finish_text(&app, cli, file, true)
}

fn run_view(args: &verb::View) -> Result<Report, Failure> {
    let verb::View {
        file,
        range,
        marks,
        names,
        width,
    } = args;
    let app = open_text(file)?;
    let blocks = match range {
        Some(range) => span(&app, range)?,
        None => 0..app.block_count(),
    };
    let view = app.get_viewport(blocks);
    let mut lines = Vec::new();
    for block in view.iter() {
        // Without --width a block is one line, which is what `view` has always printed.
        // With it, the core breaks the block and the CLI prints what any shell would
        // draw at that width — the same engine, measured one unit per character.
        let pieces = match width {
            None if *names => vec![with_marks(&block.text, &block.marks)],
            None => vec![block.text.clone()],
            Some(width) => wrapped(&app, block.index, *width)?,
        };
        for (n, piece) in pieces.into_iter().enumerate() {
            lines.push(match marks {
                false => piece,
                // Only the first line of a block carries its address, so the marks stay
                // one-per-block and a wrapped block reads as a block.
                true if n == 0 => format!(
                    "{}\t{}\t{}",
                    grind_text::loc::format(block.index),
                    describe_block(&block.kind, block.cell.as_ref()),
                    piece
                ),
                true => format!("\t\t{piece}"),
            });
        }
    }
    text_lines(lines)
}

fn run_caret(args: &verb::Caret) -> Result<Report, Failure> {
    let verb::Caret {
        file,
        at: address,
        down,
        home,
        end,
        width,
    } = args;
    let app = open_text(file)?;
    let caret = caret_at(&app, address)?;
    // Every block set alike, at one unit per character: a terminal has one font, and
    // so a document printed into one has one face. A GUI answers the same questions
    // through a `Faces` that returns a different font per block, and the core does not
    // know which of the two it is talking to.
    let faces = grind_text::Uniform::new(*width as f32, &grind_text::Fixed);
    let moved = if *home || *end {
        let (start, finish) = app
            .caret_line_bounds(caret, &faces)
            .map_err(|e| e.to_string())?;
        if *home { start } else { finish }
    } else {
        // The goal column is the caret's own x, because a single move from a script has
        // no run of keystrokes to remember one from.
        let goal = app.caret_x(caret, &faces).map_err(|e| e.to_string())?;
        app.caret_line(caret, down.unwrap_or(0) as isize, goal, &faces)
            .map_err(|e| e.to_string())?
    };
    text_lines(vec![grind_text::loc::format_offset(
        moved.block,
        moved.offset,
    )])
}

fn run_get(args: &verb::Get) -> Result<Report, Failure> {
    let verb::Get { file, at: address } = args;
    let app = open_text(file)?;
    // A note's text is read in it, through the edit that changes nothing.
    let text = in_text(&app, address, |app, address| {
        let index = at(app, address)?;
        app.input_text(index).map_err(|e| e.to_string())
    })?;
    text_lines(vec![text])
}

fn run_set(args: &verb::Set, cli: &Cli) -> Result<Report, Failure> {
    let verb::Set {
        file,
        at: address,
        text,
    } = args;
    let app = open_text(file)?;
    let text = read_stdin_if_dash(text)?;
    in_text(&app, address, |app, address| {
        let index = at(app, address)?;
        app.set_text(index, &text).map_err(|e| e.to_string())
    })?;
    finish_text(&app, cli, file, true)
}

fn run_type(args: &verb::Type, cli: &Cli) -> Result<Report, Failure> {
    let verb::Type {
        file,
        at: address,
        text,
        markdown,
    } = args;
    let app = open_text(file)?;
    let text = read_stdin_if_dash(text)?;
    in_text(&app, address, |app, address| {
        let caret = caret_at(app, address)?;
        match markdown {
            // One call rather than one per character: the notation is resolved between
            // them inside the core, so a whole line is one action and one undo step.
            true => app.type_markdown(caret, &text, None).map(|_| ()),
            false => app.insert_text(caret, &text),
        }
        .map_err(|e| e.to_string())
    })?;
    finish_text(&app, cli, file, !text.is_empty())
}

fn run_image(args: &verb::Image, cli: &Cli) -> Result<Report, Failure> {
    let verb::Image {
        file,
        at: address,
        from,
        mime,
        width,
        height,
        replace,
    } = args;
    let app = open_text(file)?;
    let caret = caret_at(&app, address)?;
    let data = std::fs::read(from).map_err(|e| format!("{}: {e}", from.display()))?;
    let mime = mime.clone().unwrap_or_else(|| sniff_image_mime(from));
    if *replace {
        app.replace_image(caret, mime, data)
    } else {
        app.insert_image(caret, mime, data, width.clone(), height.clone())
    }
    .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_erase(args: &verb::Erase, cli: &Cli) -> Result<Report, Failure> {
    let verb::Erase { file, range } = args;
    let app = open_text(file)?;
    let removed = in_text(&app, range, |app, range| {
        let (from, to) = caret_span(app, range)?;
        app.erase(from, to).map_err(|e| e.to_string())
    })?;
    finish_text(&app, cli, file, removed > 0)
}

fn run_split(args: &verb::Split, cli: &Cli) -> Result<Report, Failure> {
    let verb::Split { file, at: address } = args;
    let app = open_text(file)?;
    in_text(&app, address, |app, address| {
        let caret = caret_at(app, address)?;
        app.enter(caret).map(|_| ()).map_err(|e| e.to_string())
    })?;
    finish_text(&app, cli, file, true)
}

fn run_break(args: &verb::Break, cli: &Cli) -> Result<Report, Failure> {
    let verb::Break {
        file,
        at: address,
        remove,
    } = args;
    let app = open_text(file)?;
    let loc = grind_text::loc::parse(address).map_err(|e| e.to_string())?;
    let caret = app.resolve_caret(&loc).map_err(|e| e.to_string())?;
    let done = match (remove, loc.offset) {
        (false, Some(_)) => app.break_page(caret),
        (on, None) => app.set_page_break(caret.block, !on),
        (true, Some(_)) => {
            return Err(tr!("--remove takes a paragraph, e.g. p3, not a position in one").into());
        }
    };
    done.map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_page_setup(args: &verb::PageSetup, cli: &Cli) -> Result<Report, Failure> {
    let verb::PageSetup {
        file,
        paper,
        landscape,
        portrait,
        margins,
        top,
        bottom,
        left,
        right,
    } = args;
    let app = open_text(file)?;
    let before = app.page().unwrap_or_default();
    let mut page = before;
    if let Some(paper) = paper {
        page = page.with_paper(*paper);
    }
    if *landscape || *portrait {
        page = page.turned(*landscape);
    }
    let length = |value: &str| {
        grind_core::style::length_mm(value)
            .filter(|mm| *mm >= 0.0)
            .ok_or_else(|| tr!("{value} is not a length, e.g. 2cm or 15mm", value = value))
    };
    if let Some(all) = margins {
        page = page.with_margins(length(all)?);
    }
    for (side, value) in [
        (&mut page.top, top),
        (&mut page.bottom, bottom),
        (&mut page.left, left),
        (&mut page.right, right),
    ] {
        if let Some(value) = value {
            *side = length(value)?;
        }
    }
    if !page.has_room() {
        return Err(tr!("the margins leave no room on the page").into());
    }
    let asked = paper.is_some()
        || *landscape
        || *portrait
        || [margins, top, bottom, left, right]
            .iter()
            .any(|value| value.is_some());
    if !asked || page == before && app.page().is_some() {
        return Ok(Report::Text(report::TextReport {
            lines: vec![page.describe()],
        }));
    }
    app.set_page(page).map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_join(args: &verb::Join, cli: &Cli) -> Result<Report, Failure> {
    let verb::Join { file, at: address } = args;
    let app = open_text(file)?;
    let index = at(&app, address)?;
    app.join_block(index).map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_insert(args: &verb::Insert, cli: &Cli) -> Result<Report, Failure> {
    let verb::Insert {
        file,
        at: address,
        text,
        after,
        heading,
        list,
        numbered,
    } = args;
    let app = open_text(file)?;
    let index = match address {
        Some(address) => at(&app, address)? + usize::from(*after),
        // No address appends, which is what building a document from a script does
        // most of the time.
        None => app.block_count(),
    };
    let kind = kind_of(*heading, *list, *numbered)?;
    app.insert(index, kind, &read_stdin_if_dash(text)?)
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_alt(args: &verb::Alt, cli: &Cli) -> Result<Report, Failure> {
    let verb::Alt {
        file,
        at: address,
        title,
        description,
    } = args;
    let app = open_text(file)?;
    let caret = caret_at(&app, address)?;
    app.set_image_alt(caret, Some(title.clone()), description.clone())
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_resize_image(args: &verb::ResizeImage, cli: &Cli) -> Result<Report, Failure> {
    let verb::ResizeImage {
        file,
        at: address,
        width,
        height,
    } = args;
    let app = open_text(file)?;
    let caret = caret_at(&app, address)?;
    app.resize_image(caret, width.clone(), height.clone())
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_move_image(args: &verb::MoveImage, cli: &Cli) -> Result<Report, Failure> {
    let verb::MoveImage { file, from, to } = args;
    let app = open_text(file)?;
    let from = caret_at(&app, from)?;
    let to = caret_at(&app, to)?;
    app.move_image(from, to).map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_import_md(args: &verb::ImportMd, cli: &Cli) -> Result<Report, Failure> {
    let verb::ImportMd {
        file,
        source,
        at: address,
        after,
    } = args;
    let app = open_text(file)?;
    let index = match address {
        Some(address) => at(&app, address)? + usize::from(*after),
        None => app.block_count(),
    };
    let markdown = read_text_file_or_stdin(source)?;
    let resolve = grind_text::commonmark::beside(Path::new(source));
    let resolve: &grind_text::commonmark::Resolve = match source.as_str() {
        "-" => &grind_text::commonmark::nowhere,
        _ => &resolve,
    };
    app.import_markdown(index, &markdown, resolve)
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_export_pdf(args: &verb::ExportPdf, cli: &Cli) -> Result<Report, Failure> {
    let verb::ExportPdf {
        file,
        out,
        paper,
        title,
        bundled_fonts,
        without_properties,
        strict,
    } = args;
    let (app, import) = open_text_to_export(file, Some(out), *strict, cli)?;
    let title = title.clone().or_else(|| {
        file.file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
    });
    let options = grind_print::Options {
        paper: *paper,
        title,
        properties: pdf_properties(*without_properties),
    };
    grind_print::update_contents(&app, fonts(&app, *bundled_fonts), &options)?;
    let (bytes, report) = grind_print::export(&app, fonts(&app, *bundled_fonts), &options)?;
    crate::write::bytes(out, &bytes)?;
    Ok(Report::Pdf(report::PdfReport::new(show_path(out), &report)).with(import))
}

fn run_pages(args: &verb::Pages) -> Result<Report, Failure> {
    let verb::Pages {
        file,
        paper,
        bundled_fonts,
    } = args;
    let app = open_text(file)?;
    let options = grind_print::Options {
        paper: *paper,
        title: None,
        properties: pdf_properties(false),
    };
    grind_print::update_contents(&app, fonts(&app, *bundled_fonts), &options)?;
    let at = |caret: Option<grind_text::Caret>| {
        caret.map_or_else(
            || "-".to_owned(),
            |c| grind_text::loc::format_offset(c.block, c.offset),
        )
    };
    let pages = grind_print::pages(&app, fonts(&app, *bundled_fonts), &options);
    text_lines(
        pages
            .into_iter()
            .enumerate()
            .map(|(number, (start, end))| format!("{}\t{}\t{}", number + 1, at(start), at(end)))
            .collect(),
    )
}

fn run_locate(args: &verb::Locate) -> Result<Report, Failure> {
    let verb::Locate {
        file,
        at: address,
        paper,
        bundled_fonts,
    } = args;
    let app = open_text(file)?;
    let caret = caret_at(&app, address)?;
    let options = grind_print::Options {
        paper: *paper,
        title: None,
        properties: pdf_properties(false),
    };
    grind_print::update_contents(&app, fonts(&app, *bundled_fonts), &options)?;
    let (doc, _) = grind_print::typeset(&app, fonts(&app, *bundled_fonts), &options);
    let spot = grind_print::place::locate(&doc, caret)
        .ok_or_else(|| tr!("{address} is on no page", address = address))?;
    text_lines(vec![format!(
        "{}\t{:.2}\t{:.2}\t{:.2}",
        spot.page + 1,
        spot.x,
        spot.top,
        spot.height
    )])
}

fn run_hit(args: &verb::Hit) -> Result<Report, Failure> {
    let verb::Hit {
        file,
        page,
        x,
        y,
        paper,
        bundled_fonts,
    } = args;
    let app = open_text(file)?;
    let options = grind_print::Options {
        paper: *paper,
        title: None,
        properties: pdf_properties(false),
    };
    grind_print::update_contents(&app, fonts(&app, *bundled_fonts), &options)?;
    let (doc, _) = grind_print::typeset(&app, fonts(&app, *bundled_fonts), &options);
    let index = page.checked_sub(1).ok_or(tr!("pages are counted from 1"))?;
    let count = doc.pages.len();
    if index >= count {
        return Err(tr!(
            "there is no page {page}: the document has {count}",
            page = page,
            count = count
        )
        .into());
    }
    let caret = grind_print::place::hit(&doc, index, *x, *y)
        .ok_or_else(|| tr!("page {page} has no text", page = page))?;
    text_lines(vec![grind_text::loc::format_offset(
        caret.block,
        caret.offset,
    )])
}

fn run_preview(args: &verb::Preview) -> Result<Report, Failure> {
    let verb::Preview {
        file,
        out,
        page,
        dpi,
        paper,
        bundled_fonts,
    } = args;
    let app = open_text(file)?;
    let options = grind_print::Options {
        paper: *paper,
        title: None,
        properties: pdf_properties(false),
    };
    grind_print::update_contents(&app, fonts(&app, *bundled_fonts), &options)?;
    if !(1.0..=1200.0).contains(dpi) {
        return Err(tr!("--dpi {dpi}: between 1 and 1200", dpi = dpi).into());
    }
    let index = page.checked_sub(1).ok_or(tr!("pages are counted from 1"))?;
    let raster = grind_print::preview(
        &app,
        fonts(&app, *bundled_fonts),
        &options,
        index,
        dpi / 72.0,
    )?;
    crate::write::bytes(out, raster.png())?;
    text_lines(vec![show_path(out)])
}

fn run_export_md(args: &verb::ExportMd, cli: &Cli) -> Result<Report, Failure> {
    let verb::ExportMd {
        file,
        range,
        out,
        images_dir,
        inline_images,
        strict,
    } = args;
    use grind_text::commonmark::Pictures;
    let (app, import) = open_text_to_export(file, out.as_deref(), *strict, cli)?;
    let blocks = match range {
        Some(range) => span(&app, range)?,
        None => 0..app.block_count(),
    };
    let pictures = match (images_dir, out) {
        _ if *inline_images => Pictures::Inline,
        (Some(dir), _) => Pictures::Files { dir: dir.clone() },
        (None, Some(path)) => Pictures::beside(&path.display().to_string()),
        (None, None) => Pictures::Inline,
    };
    let exported = app
        .export_markdown(blocks, &pictures)
        .map_err(|e| e.to_string())?;
    let report = if let Some(path) = out {
        crate::write::nobody_has_open(path)?;
        exported.save(path)?;
        let mut written = vec![show_path(path)];
        let base = path.parent().unwrap_or(Path::new(""));
        written.extend(
            exported
                .pictures
                .iter()
                .map(|p| show_path(&base.join(&p.path))),
        );
        text_lines(written)
    } else {
        // To stdout, its pictures — when it has any — relative to here.
        for picture in &exported.pictures {
            let path = Path::new(&picture.path);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            crate::write::bytes(path, &picture.data)?;
        }
        let markdown = exported.markdown;
        text_lines(
            markdown
                .trim_suffix('\n')
                .split('\n')
                .map(str::to_owned)
                .collect(),
        )
    }?;
    Ok(report.with(import))
}

fn run_table(args: &verb::Table, cli: &Cli) -> Result<Report, Failure> {
    let verb::Table {
        file,
        at: address,
        show,
        after,
        rows,
        columns,
        name,
        cells,
    } = args;
    let app = open_text(file)?;
    if *show {
        let index = at(&app, address.as_deref().unwrap_or("p1"))?;
        let table = app.table(index).ok_or_else(|| {
            tr!(
                "{address} is not in a table",
                address = grind_text::loc::format(index)
            )
        })?;
        return text_lines(vec![format!(
            "{}\t{} rows\t{} columns\t{}:{}\t{} header rows",
            table.name,
            table.rows,
            table.columns,
            grind_text::loc::format(table.blocks.start),
            grind_text::loc::format(table.blocks.end - 1),
            table.header_rows,
        )]);
    }
    let index = match address {
        Some(address) => at(&app, address)? + usize::from(*after),
        None => app.block_count(),
    };
    match cells {
        Some(cells) => {
            let cells = read_stdin_if_dash(cells)?;
            let cells = grind_core::table_from_html(&cells).unwrap_or_else(|| {
                cells
                    .lines()
                    .map(|row| row.split('\t').map(str::to_owned).collect())
                    .collect()
            });
            app.insert_table_with(index, &cells, name.clone())
        }
        None => app.insert_table(index, *rows, *columns, name.clone()),
    }
    .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_table_header(args: &verb::TableHeader, cli: &Cli) -> Result<Report, Failure> {
    let verb::TableHeader {
        file,
        at: address,
        rows,
    } = args;
    let app = open_text(file)?;
    let index = at(&app, address)?;
    app.set_header_rows(index, *rows)
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_table_width(args: &verb::TableWidth, cli: &Cli) -> Result<Report, Failure> {
    let verb::TableWidth {
        file,
        at: address,
        column,
        width,
        equal,
    } = args;
    let app = open_text(file)?;
    let index = at(&app, address)?;
    match (column, width) {
        (Some(column), Some(width)) => {
            let width = grind_core::style::length_mm(width)
                .ok_or_else(|| tr!("`{width}` is not a length, such as 3cm", width = width))?;
            app.set_column_width(index, column - 1, width)
        }
        _ if *equal => app.equal_columns(index),
        _ => {
            let widths = app.column_widths(index).ok_or_else(|| {
                tr!(
                    "{address} is not in a table",
                    address = grind_text::loc::format(index)
                )
            })?;
            return text_lines(
                widths
                    .iter()
                    .map(|mm| format!("{:.2}cm", mm / 10.0))
                    .collect(),
            );
        }
    }
    .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_table_merge(args: &verb::TableMerge, cli: &Cli) -> Result<Report, Failure> {
    let verb::TableMerge {
        file,
        range,
        unmerge,
    } = args;
    let app = open_text(file)?;
    let blocks = cells(&app, range)?;
    if *unmerge {
        app.unmerge_cells(blocks.start)
    } else {
        app.merge_cells(blocks.start, blocks.end.saturating_sub(1))
            .map(|_| ())
    }
    .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_table_insert(args: &verb::TableInsert, cli: &Cli) -> Result<Report, Failure> {
    let verb::TableInsert { file, range, side } = args;
    let app = open_text(file)?;
    let blocks = cells(&app, range)?;
    let (axis, after) = match side {
        Side::Above => (Axis::Rows, false),
        Side::Below => (Axis::Rows, true),
        Side::Left => (Axis::Columns, false),
        Side::Right => (Axis::Columns, true),
    };
    app.insert_table_lines(axis, blocks.start, blocks.end.saturating_sub(1), after)
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_table_delete(args: &verb::TableDelete, cli: &Cli) -> Result<Report, Failure> {
    let verb::TableDelete { file, range, lines } = args;
    let app = open_text(file)?;
    let blocks = cells(&app, range)?;
    let axis = match lines {
        Lines::Rows => Axis::Rows,
        Lines::Columns => Axis::Columns,
    };
    app.delete_table_lines(axis, blocks.start, blocks.end.saturating_sub(1))
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_project(args: &verb::Project) -> Result<Report, Failure> {
    let verb::Project {
        file,
        tokens,
        anchors,
        as_read,
    } = args;
    let app = open_text(file)?;
    if *as_read {
        as_read_report(file, app.source_anchors())
    } else {
        project_report(&app.project(), *tokens, *anchors)
    }
}

fn run_lint(args: &verb::Lint) -> Result<Report, Failure> {
    let verb::Lint {
        file,
        hints,
        off,
        rules,
    } = args;
    if *rules {
        Ok(rule_list(&grind_text::lint::RULES))
    } else {
        Ok(lint_report(
            file,
            open_text_checked(file, *hints)?.lint(&lint_options(*hints, off)),
        ))
    }
}

fn run_delete(args: &verb::Delete, cli: &Cli) -> Result<Report, Failure> {
    let verb::Delete { file, range } = args;
    let app = open_text(file)?;
    let blocks = span(&app, range)?;
    let removed = app.delete(blocks).map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, removed > 0)
}

fn run_move(args: &verb::Move, cli: &Cli) -> Result<Report, Failure> {
    let verb::Move { file, range, to } = args;
    let app = open_text(file)?;
    let blocks = span(&app, range)?;
    let landing = at(&app, to)?;
    let moved = app
        .move_blocks(blocks, landing)
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, moved > 0)
}

fn run_style(args: &verb::Style, cli: &Cli) -> Result<Report, Failure> {
    let verb::Style { file, range, style } = args;
    let app = open_text(file)?;
    let blocks = span(&app, range)?;
    let changed = app
        .set_style(blocks, style.clone())
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, changed > 0)
}

fn run_kind(args: &verb::Kind, cli: &Cli) -> Result<Report, Failure> {
    let verb::Kind {
        file,
        range,
        heading,
        list,
        numbered,
    } = args;
    let app = open_text(file)?;
    let blocks = cells(&app, range)?;
    let changed = app
        .set_kinds(blocks, &kind_of(*heading, *list, *numbered)?, None)
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, changed > 0)
}

fn run_list(args: &verb::List, cli: &Cli) -> Result<Report, Failure> {
    let verb::List {
        file,
        range,
        numbered,
    } = args;
    let app = open_text(file)?;
    let blocks = span(&app, range)?;
    app.set_list(blocks, *numbered).map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_note(args: &verb::Note, cli: &Cli) -> Result<Report, Failure> {
    let verb::Note {
        file,
        at: address,
        text,
        endnote,
    } = args;
    let app = open_text(file)?;
    let text = read_stdin_if_dash(text)?;
    let caret = caret_at(&app, address)?;
    app.insert_note(caret, *endnote, &text)
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_notes(args: &verb::Notes) -> Result<Report, Failure> {
    let verb::Notes { file } = args;
    let app = open_text(file)?;
    text_lines(
        app.notes()
            .into_iter()
            .map(|(at, note)| {
                let text: Vec<String> = note
                    .paragraphs
                    .iter()
                    .map(|paragraph| paragraph.text(1, 1))
                    .collect();
                format!(
                    "{}\t{}\t{}\t{}",
                    grind_text::loc::format_offset(at.block, at.offset),
                    if note.endnote { "endnote" } else { "footnote" },
                    note.citation,
                    text.join(" ")
                )
            })
            .collect(),
    )
}

fn run_outline(args: &verb::Outline) -> Result<Report, Failure> {
    let verb::Outline { file, filter } = args;
    let app = open_text(file)?;
    let needle = filter.as_deref().unwrap_or("").to_lowercase();
    text_lines(
        app.outline()
            .into_iter()
            .filter(|h| {
                needle.is_empty()
                    || h.text.to_lowercase().contains(&needle)
                    || h.address().contains(&needle)
            })
            .map(|h| format!("{}\t{}\t{}", h.address(), h.level, h.text))
            .collect(),
    )
}

fn run_format(args: &verb::Format, cli: &Cli) -> Result<Report, Failure> {
    let verb::Format {
        file,
        range,
        show,
        bold,
        italic,
        underline,
        strike,
        font,
        size,
        color,
        background,
    } = args;
    let app = open_text(file)?;
    if *show {
        let style = in_text(&app, range, |app, range| {
            let (from, to) = caret_span(app, range)?;
            app.char_style(from, to).map_err(|e| e.to_string())
        })?;
        return text_lines(describe_char_style(&style));
    }
    let mut style = grind_text::CharStyle {
        font_family: font.clone(),
        font_size: size.clone(),
        color: color.clone(),
        background: background.clone(),
        ..grind_text::CharStyle::default()
    };
    style.set_bold(*bold);
    style.set_italic(*italic);
    style.set_underlined(*underline);
    style.set_struck(*strike);
    let changed = in_text(&app, range, |app, range| {
        let (from, to) = caret_span(app, range)?;
        app.set_char_style(from, to, &style)
            .map_err(|e| e.to_string())
    })?;
    finish_text(&app, cli, file, changed > 0)
}

fn run_inspect(args: &verb::Inspect) -> Result<Report, Failure> {
    let verb::Inspect { file, range } = args;
    let app = open_text(file)?;
    let (from, to) = caret_span(&app, range)?;
    let seen = grind_text::inspect::at(&app, from, to).map_err(|e| e.to_string())?;
    Ok(lines(inspection(&seen).into_iter()))
}

fn run_link(args: &verb::Link, cli: &Cli) -> Result<Report, Failure> {
    let verb::Link {
        file,
        range,
        target,
        remove,
    } = args;
    let app = open_text(file)?;
    let (from, to) = caret_span(&app, range)?;
    let link_at = |at| app.link_at(at).map_err(|e| e.to_string());
    if *remove {
        let Some((from, to)) = app.link_span(from, to).map_err(|e| e.to_string())? else {
            return Err(tr!("no link at {range}", range = range).into());
        };
        let changed = app.set_link(from, to, None).map_err(|e| e.to_string())?;
        return finish_text(&app, cli, file, changed > 0);
    }
    let Some(target) = target else {
        let shown = if from == to {
            link_at(from)?.map(|link| (link.from, link.to, link.href))
        } else {
            app.link(from, to)
                .map_err(|e| e.to_string())?
                .map(|href| (from, to, href))
        };
        return text_lines(
            shown
                .map(|(from, to, href)| {
                    format!(
                        "{}:{}\t{href}",
                        grind_text::loc::format_offset(from.block, from.offset),
                        grind_text::loc::format_offset(to.block, to.offset),
                    )
                })
                .into_iter()
                .collect(),
        );
    };
    app.link_here(from, to, target).map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, true)
}

fn run_formatting(args: &verb::Formatting) -> Result<Report, Failure> {
    let verb::Formatting { file } = args;
    let app = open_text(file)?;
    text_lines(
        app.formatting()
            .into_iter()
            .map(|b| {
                format!(
                    "{}\t{}\t{}",
                    grind_text::loc::format(b.index),
                    b.style.as_deref().unwrap_or("(direct)"),
                    b.text
                )
            })
            .collect(),
    )
}

fn run_find(args: &verb::Find) -> Result<Report, Failure> {
    let verb::Find {
        file,
        needle,
        ignore_case,
    } = args;
    let app = open_text(file)?;
    let hits = if *ignore_case {
        app.find_ignoring_case(needle)
    } else {
        app.find(needle)
    };
    text_lines(
        hits.into_iter()
            .map(|m| format!("{}\t{}", m.address(), m.text))
            .collect(),
    )
}

fn run_replace(args: &verb::Replace, cli: &Cli) -> Result<Report, Failure> {
    let verb::Replace {
        file,
        needle,
        replacement,
    } = args;
    let app = open_text(file)?;
    let changed = app
        .replace(needle, replacement)
        .map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, changed > 0)
}

fn run_spell(args: &verb::Spell) -> Result<Report, Failure> {
    let verb::Spell {
        file,
        range,
        language,
        suggest,
        add,
    } = args;
    if let Some(word) = add {
        let path = grind_spell::personal::add(word).map_err(|e| e.to_string())?;
        return text_lines(vec![format!("{word}\t{}", path.display())]);
    }
    let file = file.as_deref().expect("clap requires a file without --add");
    let app = open_text(file)?;
    // Without --language, the language the person remembered for text documents, if
    // they chose one; `off` is for the windows and `lint`, and an explicit `spell`
    // is asked for, so it still checks.
    let named = match language.as_deref() {
        Some(tag) => Some(spell_language(tag)?),
        None => match grind_spell::preference::load(DocumentKind::Text) {
            grind_spell::Setting::In(language) => Some(language),
            _ => None,
        },
    };
    let (choice, _) = grind_spell::attach(&app, named).map_err(|e| e.to_string())?;
    eprintln!(
        "grind: {}",
        tr!("checking in {language}", language = choice.describe())
    );
    let blocks = match range {
        Some(range) => span(&app, range)?,
        None => 0..app.block_count(),
    };
    let mut wrong = app.misspellings(blocks.clone());
    wrong.extend(app.note_misspellings(blocks));
    wrong.sort_by_key(|wrong| (wrong.block, wrong.offset, wrong.note));
    text_lines(
        wrong
            .into_iter()
            .map(|wrong| {
                if *suggest {
                    format!(
                        "{}\t{}\t{}",
                        wrong.address(),
                        wrong.word,
                        app.suggest(&wrong.word).join(", ")
                    )
                } else {
                    format!("{}\t{}", wrong.address(), wrong.word)
                }
            })
            .collect(),
    )
}

fn run_grammar(args: &verb::Grammar) -> Result<Report, Failure> {
    let verb::Grammar { file, range, picky } = args;
    let app = open_text(file)?;
    let setting = grind_grammar::setting::Setting::load();
    app.set_checker(Some(std::sync::Arc::new(grind_grammar::Builtin {
        picky: *picky || setting.style,
        ignored: setting.ignored,
    })));
    let blocks = match range {
        Some(range) => span(&app, range)?,
        None => 0..app.block_count(),
    };
    let viewport = app.get_viewport(blocks.clone());
    let mut flags = app.grammar(blocks.clone());
    flags.extend(app.note_grammar(blocks));
    flags.sort_by_key(|f| (f.caret(), f.mark.is_some(), f.block, f.finding.range.start));
    text_lines(
        flags
            .into_iter()
            .map(|flag| {
                let text = match flag.mark {
                    Some(mark) => app
                        .in_note(mark, |note| {
                            let views = note.get_viewport(flag.block..flag.block + 1);
                            Ok(views.iter().next().map(|view| view.text.clone()))
                        })
                        .ok()
                        .flatten()
                        .unwrap_or_default(),
                    None => viewport
                        .iter()
                        .find(|view| view.index == flag.block)
                        .map_or_default(|view| view.text.clone()),
                };
                let range = flag.finding.range.clone();
                let covered: String = text.chars().skip(range.start).take(range.len()).collect();
                format!(
                    "{}\t{}\t{}\t{covered}\t{}\t{}",
                    flag.address(),
                    flag.finding.rule,
                    flag.finding.kind.as_str(),
                    flag.finding.message,
                    flag.finding.replacements.join(", ")
                )
            })
            .collect(),
    )
}

fn run_correct(args: &verb::Correct, cli: &Cli) -> Result<Report, Failure> {
    let verb::Correct {
        file,
        at: address,
        word,
        with,
    } = args;
    let app = open_text(file)?;
    in_text(&app, address, |app, address| {
        let caret = caret_at(app, address)?;
        app.correct(caret, word, with).map_err(|e| e.to_string())
    })?;
    finish_text(&app, cli, file, word != with)
}

fn run_name(args: &verb::Name, cli: &Cli) -> Result<Report, Failure> {
    let verb::Name {
        file,
        name,
        at: address,
        delete,
    } = args;
    let app = open_text(file)?;
    let Some(name) = name else {
        return text_lines(
            app.bookmarks()
                .into_iter()
                .map(|(name, index)| format!("#{name}\t{}", grind_text::loc::format(index)))
                .collect(),
        );
    };
    let target = match (delete, address) {
        (true, _) => None,
        (false, Some(address)) => Some(at(&app, address)?),
        (false, None) => {
            // Reading one back, rather than setting it — the same shape `grind sheet
            // name <name>` has.
            let index = app
                .bookmarks()
                .into_iter()
                .find(|(n, _)| n == name)
                .map(|(_, index)| index)
                .ok_or_else(|| tr!("no bookmark named {name}", name = name))?;
            return text_lines(vec![format!("#{name}\t{}", grind_text::loc::format(index))]);
        }
    };
    let changed = app.set_bookmark(name, target).map_err(|e| e.to_string())?;
    finish_text(&app, cli, file, changed)
}

fn run_contents(args: &verb::Contents, cli: &Cli) -> Result<Report, Failure> {
    let verb::Contents {
        file,
        at: address,
        levels,
        title,
        bundled_fonts,
    } = args;
    let app = open_text(file)?;
    if let Some(address) = address {
        let index = at(&app, address)?;
        app.insert_contents(index, *levels, title)
            .map_err(|e| e.to_string())?;
    } else if !app.has_contents() {
        return Err(tr!("there is no table of contents: give an address to insert one").into());
    }
    let options = grind_print::Options::default();
    let changed = grind_print::update_contents(&app, fonts(&app, *bundled_fonts), &options)?;
    finish_text(&app, cli, file, address.is_some() || changed)
}

fn run_words(args: &verb::Words) -> Result<Report, Failure> {
    let verb::Words { file } = args;
    let app = open_text(file)?;
    Ok(Report::TextDocument(text_document(
        &app, file, false, false,
    )))
}

/// Guess a MIME type from a file's extension — good enough for `grind text image`'s default,
/// and always overridable with `--mime` for anything this misses.
fn sniff_image_mime(path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        _ => "application/octet-stream",
    }
    .to_owned()
}

/// What a block is, for `--marks`: its kind, and the cell it is in when it is in one.
///
/// A cell reads as `Prices!r1c2` — the table's name and the coordinate — because a paragraph
/// inside a table is still `p12` and nothing else in this line would say it is in one.
fn describe_block(kind: &grind_text::BlockKind, cell: Option<&grind_text::Cell>) -> String {
    let kind = describe_kind(kind);
    match cell {
        Some(cell) => format!("{kind} {}!r{}c{}", cell.table, cell.row, cell.column),
        None => kind,
    }
}

fn describe_kind(kind: &grind_text::BlockKind) -> String {
    match kind {
        grind_text::BlockKind::Paragraph => "p".to_owned(),
        grind_text::BlockKind::Heading { level } => format!("h{level}"),
        grind_text::BlockKind::ListItem {
            depth,
            numbered: false,
        } => format!("li{depth}"),
        grind_text::BlockKind::ListItem { depth, .. } => format!("ol{depth}"),
    }
}

/// `grind text format --show`, as lines: one `property<TAB>value` per property that is set, and
/// nothing for a plain span. The values are ODF's own (`bold`, `12pt`, `#001f3f`); a property
/// the span does not agree about is absent, as over a mixed selection
/// (`grind_text::App::char_style`).
fn describe_char_style(style: &grind_text::CharStyle) -> Vec<String> {
    [
        ("font", &style.font_family),
        ("size", &style.font_size),
        ("weight", &style.font_weight),
        ("style", &style.font_style),
        ("underline", &style.underline),
        ("strike", &style.line_through),
        ("color", &style.color),
        ("background", &style.background),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.as_ref().map(|value| format!("{name}\t{value}")))
    .collect()
}

/// An inspection as the lines `grind text inspect` prints.
fn inspection(seen: &grind_text::inspect::Inspection) -> Vec<(String, String)> {
    use grind_text::inspect::{Fact, State, Subject};
    let subject = match seen.subject {
        Subject::Caret => "caret",
        Subject::Text => "text",
        Subject::Picture => "picture",
    };
    let mut out = vec![("subject".to_owned(), subject.to_owned())];
    for fact in &seen.facts {
        match fact {
            Fact::Kind(kind) => out.push(("kind".into(), block_kind(kind))),
            Fact::Counted { words, characters } => {
                out.push(("words".into(), words.to_string()));
                out.push(("characters".into(), characters.to_string()));
            }
            Fact::Blocks(n) => out.push(("blocks".into(), n.to_string())),
            Fact::InTable { row, column } => out.push((
                "table-cell".into(),
                format!("row {} column {}", row + 1, column + 1),
            )),
            Fact::Link(href) => out.push(("link".into(), href.clone())),
            Fact::Description(text) => out.push(("description".into(), text.clone())),
        }
    }
    for (emphasis, state) in &seen.properties {
        let state = match state {
            State::On => "on",
            State::Off => "off",
            State::Mixed => "mixed",
        };
        out.push((format!("{emphasis:?}").to_lowercase(), state.to_owned()));
    }
    let verbs: Vec<String> = seen
        .verbs
        .iter()
        .map(|verb| kebab(&format!("{verb:?}")))
        .collect();
    out.push(("verbs".into(), verbs.join(" ")));
    out
}

fn block_kind(kind: &grind_text::model::BlockKind) -> String {
    use grind_text::model::BlockKind;
    match kind {
        BlockKind::Paragraph => "paragraph".to_owned(),
        BlockKind::Heading { level } => format!("heading {level}"),
        BlockKind::ListItem {
            depth,
            numbered: false,
        } => format!("list item, depth {depth}"),
        BlockKind::ListItem { depth, .. } => format!("numbered item, depth {depth}"),
    }
}
