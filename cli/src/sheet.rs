// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//! `grind sheet …`: one function per subcommand, each driving [`App`].

use super::{
    Align, App, Cell, CellStyle, CellValue, CellsReport, Cli, Command, DocumentKind, Failure,
    Overlays, PasteOp, Path, Pos, RecalcMode, Report, Say, Shown, Style, TextReport, VAlign, a1,
    as_read_report, as_saved, check_spelling, column_name, finish, fit, kebab, kind, lines,
    lint_options, lint_report, load, load_to_export, numfmt, pdf_properties, project_report,
    read_stdin_if_dash, read_text_file_or_stdin, report, rule_list, show_path, spell_language,
    style, text_lines,
};
use grind_core::{tr, tr_n};
use std::fmt::Write as _;

use crate::args::sheet as verb;
use crate::args::{ScaleEnd, ValidateAccepts};
use grind_sheet::clip::Operation;
use grind_sheet::filter::Condition;
use grind_sheet::validation::{self, Accepts, Measure, Test};
use grind_sheet::{BarAxis, BarEnd, BarSide, DataBar};

/// What a rename did besides the renaming, for a name and for a sheet.
fn renamed(count: usize, name: &str) -> String {
    tr_n!(
        "{count} reference rewritten to \"{name}\"; `grind sheet undo` takes the whole rename back",
        "{count} references rewritten to \"{name}\"; `grind sheet undo` takes the whole rename back",
        count,
        name = name
    )
}

/// [`load`], with spelling checked the way the person has said spreadsheets should be
/// — what `lint` opens with, so its `misspelt` rule has something to ask,
/// and stays silent once spelling is turned off.
fn load_checked(file: &Path, cli: &Cli) -> Result<App, String> {
    let app = load(file, cli)?;
    check_spelling(&app);
    Ok(app)
}

pub(super) fn run_sheet(command: &Command, cli: &Cli) -> Result<Report, Failure> {
    match command {
        Command::Import(args) => run_import(args, cli),
        Command::New(args) => run_new(args, cli),
        Command::Locale(args) => run_locale(args, cli),
        Command::Get(args) => run_get(args, cli),
        Command::View(args) => run_view(args, cli),
        Command::Project(args) => run_project(args, cli),
        Command::Lint(args) => run_lint(args, cli),
        Command::Set(args) => run_set(args, cli),
        Command::Paste(args) => run_paste(args, cli),
        Command::ImportCsv(args) => run_import_csv(args, cli),
        Command::ExportCsv(args) => run_export_csv(args, cli),
        Command::Fill(args) => run_fill(args, cli),
        Command::Sort(args) => run_sort(args, cli),
        Command::InsertRows(args) => run_insert_rows(args, cli),
        Command::DeleteRows(args) => run_delete_rows(args, cli),
        Command::InsertCols(args) => run_insert_cols(args, cli),
        Command::DeleteCols(args) => run_delete_cols(args, cli),
        Command::Extend(args) => run_extend(args, cli),
        Command::Eval(args) => run_eval(args, cli),
        Command::Clear(args) => run_clear(args, cli),
        Command::Format(args) => run_format(args, cli),
        Command::Style(args) => run_style(args, cli),
        Command::Width(args) => run_width(args, cli),
        Command::Height(args) => run_height(args, cli),
        Command::CloneFormat(args) => run_clone_format(args, cli),
        Command::NormalizeLocale(args) => run_normalize_locale(args, cli),
        Command::Fit(args) => run_fit(args, cli),
        Command::Hide(args) => run_hide(args, cli),
        Command::Merge(args) => run_merge(args, cli),
        Command::Checkbox(args) => run_checkbox(args, cli),
        Command::Comment(args) => run_comment(args, cli),
        Command::Link(args) => run_link(args, cli),
        Command::Rule(args) => run_rule(args, cli),
        Command::DataBar(args) => run_data_bar(args, cli),
        Command::Validate(args) => run_validate(args, cli),
        Command::Extract(args) => run_extract(args, cli),
        Command::Name(args) => run_name(args, cli),
        Command::Filter(args) => run_filter(args, cli),
        Command::FormatTable(args) => run_format_table(args, cli),
        Command::Add(args) => run_add(args, cli),
        Command::Move(args) => run_move(args, cli),
        Command::Rename(args) => run_rename(args, cli),
        Command::Freeze(args) => run_freeze(args, cli),
        Command::PrintRange(args) => run_print_range(args, cli),
        Command::PrintRepeat(args) => run_print_repeat(args, cli),
        Command::HideSheet(args) => run_hide_sheet(args, cli),
        Command::Remove(args) => run_remove(args, cli),
        Command::Recalc(args) => run_recalc(args, cli),
        Command::Undo(args) => run_undo(args, cli),
        Command::Redo(args) => run_redo(args, cli),
        Command::Fmt(args) => run_fmt(args),
        Command::Spell(args) => run_spell(args, cli),
        Command::Correct(args) => run_correct(args, cli),
        Command::Find(args) => run_find(args, cli),
        Command::Replace(args) => run_replace(args, cli),
        Command::Calculations(args) => run_calculations(args, cli),
        Command::Functions(args) => run_functions(args),
        Command::ChartAdd(args) => run_chart_add(args, cli),
        Command::ChartEdit(args) => run_chart_edit(args, cli),
        Command::ChartList(args) => run_chart_list(args, cli),
        Command::Inspect(args) => run_inspect(args, cli),
        Command::Dependencies(args) => run_dependencies(args, cli),
        Command::ChartRemove(args) => run_chart_remove(args, cli),
        Command::ChartExport(args) => run_chart_export(args, cli),
        Command::ExportPdf(args) => run_export_pdf(args, cli),
        Command::ChartReshape(args) => run_chart_reshape(args, cli),
        Command::ChartStyle(args) => run_chart_style(args, cli),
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
    let (document, report) = grind_xlsx::import_file(input).map_err(|e| e.to_string())?;
    // A strict import that lost something writes nothing: a pipeline told to fail on a
    // loss should not find a lossy file where it asked for one.
    let refused = *strict && !report.lossless();
    if !cli.dry_run && !refused {
        // Written by *our* writer, so R2 applies to the result unchanged: an imported
        // document validates against the ODF schema like any other. There is no `App`
        // in this path — an import is a file-to-file translation, not an edit — which
        // is also why `cli/tests/parity.rs` is undisturbed by it.
        let form = grind_sheet::Form::from_path(output, crate::in_doubt());
        let bytes = grind_sheet::write_bytes(&document, form).map_err(|e| e.to_string())?;
        crate::write::bytes(output, as_saved(bytes)?)?;
    }
    Ok(Report::Import(Box::new(report::ImportReport::new(
        &show_path(input),
        &show_path(output),
        &document,
        &report,
        !cli.dry_run && !refused,
        *strict,
    ))))
}

fn run_new(args: &verb::New, cli: &Cli) -> Result<Report, Failure> {
    let verb::New {
        file,
        force,
        locale,
        from,
    } = args;
    if file.exists() && !force {
        return Err(tr!("{file} exists; pass --force", file = file.display()).into());
    }
    let app = App::new();
    // Born with its locale rather than given one, so a new document opens with nothing
    // to undo.
    let locale = locale
        .clone()
        .or_else(grind_sheet::locale::from_environment);
    if let Some(starter) = from {
        app.open_bytes(starter.name, &starter.document(locale)?)
            .say()?;
    } else if locale.is_some() {
        let doc = grind_sheet::Document {
            locale,
            ..Default::default()
        };
        let bytes = grind_sheet::write_bytes(&doc, grind_sheet::Form::Flat).say()?;
        app.open_bytes("new.fods", &bytes).say()?;
    }
    finish(&app, cli, file, true)
}

fn run_locale(args: &verb::Locale, cli: &Cli) -> Result<Report, Failure> {
    let verb::Locale { file, tag, clear } = args;
    let app = load(file, cli)?;
    if tag.is_none() && !clear {
        // The tag, then a number spelled the document's way, so `1.234,5` says at once
        // which sign is the decimal one.
        let locale = app.locale();
        let shown = locale
            .as_ref()
            .map_or_else(|| "none".to_owned(), grind_sheet::locale::Locale::tag);
        let sample = grind_sheet::locale::sample(locale.as_ref());
        return Ok(Report::Text(TextReport {
            lines: vec![format!("{shown}\t{sample}")],
        }));
    }
    let before = app.locale();
    app.set_locale(tag.clone()).say()?;
    finish(&app, cli, file, app.locale() != before)
}

fn run_get(args: &verb::Get, cli: &Cli) -> Result<Report, Failure> {
    let verb::Get {
        file,
        address,
        formula,
        input,
        value,
        raw,
    } = args;
    let app = load(file, cli)?;
    let reference = a1::parse(address).say()?;
    if !a1::is_single(&reference) {
        return Err(tr!(
            "{address}: get takes one cell, not a range",
            address = address
        )
        .into());
    }
    let (sheet, pos, _) = a1::resolve(&app, &reference).say()?;
    if *formula {
        let source = app.formula(sheet, pos).say()?.unwrap_or_default();
        return Ok(Report::Text(TextReport {
            lines: vec![source],
        }));
    }
    if *input {
        // What a GUI puts in its formula bar, and what `sheet set` takes back
        // unchanged — the same text, because it is the same rule.
        return Ok(Report::Text(TextReport {
            lines: vec![app.input_text(sheet, pos).say()?],
        }));
    }
    if *value {
        return Ok(Report::Text(TextReport {
            lines: vec![app.value_text(sheet, pos).say()?],
        }));
    }
    Ok(Report::Cells(cells(
        &app,
        file,
        sheet,
        pos,
        pos,
        u32::MAX,
        if *raw { Shown::Value } else { Shown::Text },
        Overlays::NONE,
    )?))
}

fn run_view(args: &verb::View, cli: &Cli) -> Result<Report, Failure> {
    let verb::View {
        file,
        address,
        max_rows,
        raw,
        roles,
        names,
        formulas,
        findings,
    } = args;
    let app = load(file, cli)?;
    let (sheet, start, end) = if let Some(address) = address {
        a1::resolve(&app, &a1::parse(address).say()?).say()?
    } else {
        // No range given: everything the sheet uses.
        let (rows, cols) = app.used_extent(0).say()?;
        let last = Pos::new(rows.saturating_sub(1), cols.saturating_sub(1));
        (0, Pos::new(0, 0), last)
    };
    // `--formulas --names` is the one combination that means something together:
    // the formula column, read through the names. The rest are one column each.
    let shown = match (*raw, *roles, *names, *formulas) {
        _ if *findings => Shown::Findings,
        (true, ..) => Shown::Value,
        (_, true, ..) => Shown::Role,
        (.., true) => Shown::Formula,
        (_, _, true, _) => Shown::Name,
        _ => Shown::Text,
    };
    let overlays = Overlays {
        roles: *roles,
        names: *names,
        findings: *findings,
    };
    Ok(Report::Cells(cells(
        &app, file, sheet, start, end, *max_rows, shown, overlays,
    )?))
}

fn run_project(args: &verb::Project, cli: &Cli) -> Result<Report, Failure> {
    let verb::Project {
        file,
        tokens,
        anchors,
        as_read,
    } = args;
    let app = load(file, cli)?;
    if *as_read {
        as_read_report(file, app.source_anchors())
    } else {
        project_report(&app.project(), *tokens, *anchors)
    }
}

fn run_lint(args: &verb::Lint, cli: &Cli) -> Result<Report, Failure> {
    let verb::Lint {
        file,
        hints,
        off,
        rules,
    } = args;
    if *rules {
        Ok(rule_list(&grind_sheet::lint::RULES))
    } else {
        Ok(lint_report(
            file,
            load_checked(file, cli)?.lint(&lint_options(*hints, off)),
        ))
    }
}

fn run_set(args: &verb::Set, cli: &Cli) -> Result<Report, Failure> {
    let verb::Set {
        file,
        address,
        value,
        today,
        text,
        display,
        recalc,
    } = args;
    let app = load(file, cli)?;
    let (sheet, pos, _) = single(&app, address)?;
    let value = match value {
        Some(value) if !*today => typed(&read_stdin_if_dash(value)?, *display)?,
        _ => grind_sheet::calendar::Day::today().iso(),
    };
    // `App::enter` is the typing rule, shared with every GUI: a leading `=` is a
    // formula stored verbatim with its cached value, a leading `'` is text, and
    // `--text` is that same rule spelled as a flag.
    let outcome = app
        .enter(sheet, pos, &forced_text(&value, *text), mode(*recalc))
        .say()?;
    // `1.5` in a German document is read as one and a half; say so, as every window does.
    if let Some(note) = outcome.note(app.locale().as_ref()) {
        eprintln!("grind: {note}");
    }
    if !*text {
        unknown_functions(&value);
    }
    finish(&app, cli, file, true)
}

fn run_paste(args: &verb::Paste, cli: &Cli) -> Result<Report, Failure> {
    let verb::Paste {
        file,
        anchor,
        rows,
        transpose,
        op,
        display,
        recalc,
    } = args;
    let app = load(file, cli)?;
    let text = read_stdin_if_dash(rows)?;
    let mut rows: Vec<Vec<String>> = match grind_core::table_from_html(&text) {
        Some(_) if !text.contains('\t') => grind_sheet::clip::pasted(None, Some(&text)),
        _ => text
            .lines()
            .map(|line| line.split('\t').map(|cell| typed(cell, *display)).collect())
            .collect::<Result<_, _>>()?,
    };
    if *transpose {
        rows = grind_sheet::clip::transpose(&rows);
    }
    let outcome = if let Some(op) = op {
        let (sheet, start, end) = a1::resolve(&app, &a1::parse(anchor).say()?).say()?;
        let op = match op {
            PasteOp::Add => Operation::Add,
            PasteOp::Subtract => Operation::Subtract,
            PasteOp::Multiply => Operation::Multiply,
            PasteOp::Divide => Operation::Divide,
        };
        app.paste_operation(sheet, start, end, &rows, op, mode(*recalc))
            .say()?
    } else {
        let (sheet, pos, _) = single(&app, anchor)?;
        app.enter_range(sheet, pos, &rows, mode(*recalc)).say()?
    };
    if let Some(note) = outcome.note(app.locale().as_ref()) {
        eprintln!("grind: {note}");
    }
    finish(&app, cli, file, outcome.cells > 0)
}

fn run_import_csv(args: &verb::ImportCsv, cli: &Cli) -> Result<Report, Failure> {
    let verb::ImportCsv {
        file,
        source,
        at,
        delimiter,
        quote,
        locale,
        text,
        formulas,
        dates,
        trim,
        recalc,
    } = args;
    let app = load(file, cli)?;
    let (sheet, pos, _) = single(&app, at)?;
    let csv = read_text_file_or_stdin(source)?;
    // Sniffing reads the file rather than its name, for the reason `grind_core::kind`
    // does: a `.csv` written by a German Excel is semicolon-separated and a `.txt`
    // written by anything is whatever it is.
    let dialect = grind_sheet::csv::Dialect {
        delimiter: delimiter.unwrap_or_else(|| grind_sheet::csv::Dialect::sniff(&csv).delimiter),
        quote: *quote,
    };
    let options = grind_sheet::csv::Import {
        dialect,
        locale: locale
            .clone()
            .or_else(|| app.locale())
            .or_else(grind_sheet::locale::from_environment),
        text: *text,
        formulas: *formulas,
        dates: *dates,
        trim: *trim,
    };
    let outcome = app
        .import_csv(sheet, pos, &csv, &options, mode(*recalc))
        .say()?;
    if let Some(note) = outcome.note(app.locale().as_ref()) {
        eprintln!("grind: {note}");
    }
    finish(&app, cli, file, outcome.cells > 0)
}

fn run_export_csv(args: &verb::ExportCsv, cli: &Cli) -> Result<Report, Failure> {
    let verb::ExportCsv {
        file,
        address,
        out,
        delimiter,
        quote,
        quote_all,
        crlf,
        bom,
        formulas,
        strict,
    } = args;
    let (app, import) = load_to_export(file, out.as_deref(), *strict, cli)?;
    // A sheet with nothing in it has no rectangle at all, and its export is an empty
    // file rather than one blank line — `used_extent` reports 0×0 and the arithmetic
    // below would otherwise clamp that to the single cell A1.
    let (sheet, start, end, empty) = if let Some(address) = address {
        let (sheet, start, end) = a1::resolve(&app, &a1::parse(address).say()?).say()?;
        (sheet, start, end, false)
    } else {
        let (rows, cols) = app.used_extent(0).say()?;
        let last = Pos::new(rows.saturating_sub(1), cols.saturating_sub(1));
        (0, Pos::new(0, 0), last, rows == 0 || cols == 0)
    };
    let options = grind_sheet::csv::Export {
        dialect: grind_sheet::csv::Dialect {
            delimiter: *delimiter,
            quote: *quote,
        },
        quote_all: *quote_all,
        crlf: *crlf,
        bom: *bom,
        formulas: *formulas,
    };
    let csv = if empty {
        String::new()
    } else {
        app.export_csv(sheet, start, end, &options).say()?
    };
    let report = match out {
        Some(path) => {
            crate::write::bytes(path, &csv)?;
            text_lines(vec![show_path(path)])
        }
        // Split rather than `lines()`, which would eat the `\r` of a CRLF file: the
        // printer puts one `\n` back after each piece, so what reaches stdout is what
        // `--out` would have written, byte for byte — an empty export included, which
        // is no output rather than one blank line.
        None if csv.is_empty() => text_lines(Vec::new()),
        None => text_lines(
            csv.trim_suffix('\n')
                .split('\n')
                .map(str::to_owned)
                .collect(),
        ),
    }?;
    Ok(report.with(import))
}

fn run_fill(args: &verb::Fill, cli: &Cli) -> Result<Report, Failure> {
    let verb::Fill {
        file,
        source,
        address,
        recalc,
    } = args;
    let app = load(file, cli)?;
    let (sheet, from, _) = single(&app, source)?;
    let (_, start, end) = a1::resolve(&app, &a1::parse(address).say()?).say()?;
    let outcome = app.fill(sheet, from, start, end, mode(*recalc)).say()?;
    finish(&app, cli, file, outcome.cells > 0)
}

fn run_sort(args: &verb::Sort, cli: &Cli) -> Result<Report, Failure> {
    let verb::Sort {
        file,
        range,
        keys,
        header,
        no_header,
        case,
        order,
    } = args;
    let app = load(file, cli)?;
    let (sheet, start, end) = a1::resolve(&app, &a1::parse(range).say()?).say()?;
    let mut keys = keys
        .iter()
        .map(|key| {
            let (column, descending) = match key.rsplit_once(':') {
                Some((column, "desc")) => (column, true),
                Some((column, "asc")) => (column, false),
                Some(_) => return Err(tr!("{key}: expected a column, C or C:desc", key = key)),
                None => (key.as_str(), false),
            };
            let (_, at, _) = single(&app, &format!("{column}1"))
                .map_err(|_| tr!("{key}: expected a column, C or C:desc", key = key))?;
            Ok(grind_sheet::SortKey {
                col: at.col,
                descending,
                list: None,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    for said in order {
        let wrong = || {
            tr!(
                "{order}: expected a column and the cells with its order, C=Ratings or C=A1:A4",
                order = said
            )
        };
        let (column, cells) = said.split_once('=').ok_or_else(wrong)?;
        let (_, at, _) = single(&app, &format!("{column}1")).map_err(|_| wrong())?;
        let key = keys.iter_mut().find(|key| key.col == at.col);
        let key = key.ok_or_else(|| {
            tr!(
                "{order}: column {column} is not one of those sorted by",
                order = said,
                column = column
            )
        })?;
        let cells = a1::cells_named(&app, sheet, cells).say()?;
        if key.list.replace(cells).is_some() {
            return Err(tr!(
                "{order}: column {column} has an order already",
                order = said,
                column = column
            )
            .into());
        }
    }
    let order = grind_sheet::SortOrder {
        keys,
        header: (*header || *no_header).then_some(*header),
        case_sensitive: *case,
    };
    let sorted = app.sort(sheet, start, end, &order).say()?;
    finish(&app, cli, file, sorted.moved > 0)
}

fn run_insert_rows(args: &verb::InsertRows, cli: &Cli) -> Result<Report, Failure> {
    let verb::InsertRows { file, at, count } = args;
    let app = load(file, cli)?;
    let (sheet, pos, _) = single(&app, at)?;
    app.insert_rows(sheet, pos.row, *count).say()?;
    finish(&app, cli, file, *count > 0)
}

fn run_delete_rows(args: &verb::DeleteRows, cli: &Cli) -> Result<Report, Failure> {
    let verb::DeleteRows { file, at, count } = args;
    let app = load(file, cli)?;
    let (sheet, pos, _) = single(&app, at)?;
    app.delete_rows(sheet, pos.row, *count).say()?;
    finish(&app, cli, file, *count > 0)
}

fn run_insert_cols(args: &verb::InsertCols, cli: &Cli) -> Result<Report, Failure> {
    let verb::InsertCols { file, at, count } = args;
    let app = load(file, cli)?;
    let (sheet, pos, _) = single(&app, at)?;
    app.insert_cols(sheet, pos.col, *count).say()?;
    finish(&app, cli, file, *count > 0)
}

fn run_delete_cols(args: &verb::DeleteCols, cli: &Cli) -> Result<Report, Failure> {
    let verb::DeleteCols { file, at, count } = args;
    let app = load(file, cli)?;
    let (sheet, pos, _) = single(&app, at)?;
    app.delete_cols(sheet, pos.col, *count).say()?;
    finish(&app, cli, file, *count > 0)
}

fn run_extend(args: &verb::Extend, cli: &Cli) -> Result<Report, Failure> {
    let verb::Extend {
        file,
        range,
        to,
        recalc,
    } = args;
    let app = load(file, cli)?;
    let (sheet, start, end) = a1::resolve(&app, &a1::parse(range).say()?).say()?;
    let (_, to, _) = single(&app, to)?;
    let outcome = app.extend(sheet, start, end, to, mode(*recalc)).say()?;
    finish(&app, cli, file, outcome.cells > 0)
}

fn run_eval(args: &verb::Eval, cli: &Cli) -> Result<Report, Failure> {
    let verb::Eval {
        file,
        address,
        formula,
        display,
        trace,
        with,
        pretty,
        width,
    } = args;
    let app = load(file, cli)?;
    let (sheet, pos, _) = single(&app, address)?;
    let formula = &typed(formula, *display)?;
    // What `set` would refuse is an error here too, not a `#NAME?` that hides why.
    app.check_formula(formula).say()?;
    unknown_functions(formula);
    // A read, not an edit: nothing is stored and nothing is written.
    let mut entries = Vec::new();
    for entry in with {
        let (cell, value) = entry
            .split_once('=')
            .ok_or_else(|| tr!("--with {entry}: expected ADDRESS=VALUE", entry = entry))?;
        let (sheet, pos, _) = single(&app, cell)?;
        entries.push((sheet, pos, value));
    }
    let overlay = app.overlay(&entries).say()?;
    if *pretty {
        let shown = grind_sheet::formula::display::to_display(formula).say()?;
        let laid = grind_sheet::formula::display::pretty(&shown, *width).say()?;
        let lines = if *trace {
            laid_out(&app, sheet, pos, &laid, &overlay)?
        } else {
            laid.lines().map(str::to_owned).collect()
        };
        return Ok(Report::Text(TextReport { lines }));
    }
    if *trace {
        return Ok(Report::Text(TextReport {
            lines: traced(&app, sheet, pos, formula, &overlay)?,
        }));
    }
    if !overlay.is_empty() {
        // `preview` has no overlay; the trace's root is the same answer with one.
        let shown = grind_sheet::formula::display::to_display(formula).say()?;
        let value = app.trace(sheet, pos, &shown, &overlay).say()?.value;
        return Ok(Report::Text(TextReport {
            lines: vec![report::show(&grind_sheet::formula::eval::to_cell(value))],
        }));
    }
    let value = app.preview(sheet, pos, formula).say()?;
    Ok(Report::Text(TextReport {
        lines: vec![report::show(&value)],
    }))
}

fn run_clear(args: &verb::Clear, cli: &Cli) -> Result<Report, Failure> {
    let verb::Clear {
        file,
        address,
        formula_only,
    } = args;
    let app = load(file, cli)?;
    if *formula_only {
        // The one form that is a cell rather than a rectangle: it keeps the value.
        let (sheet, pos, _) = single(&app, address)?;
        app.clear_formula(sheet, pos).say()?;
        return finish(&app, cli, file, true);
    }
    let (sheet, start, end) = a1::resolve(&app, &a1::parse(address).say()?).say()?;
    let changed = app.clear_range(sheet, start, end).say()?;
    finish(&app, cli, file, changed > 0)
}

fn run_format(args: &verb::Format, cli: &Cli) -> Result<Report, Failure> {
    let verb::Format {
        file,
        address,
        style,
        decimals,
        grouping,
        symbol,
        locale,
        show,
    } = args;
    let app = load(file, cli)?;
    if *show {
        return shown(&app, file, address, false, true);
    }
    let (sheet, start, end) = a1::resolve(&app, &a1::parse(address).say()?).say()?;
    let format = match style.expect("clap requires a style unless --show") {
        Style::General => None,
        Style::Datetime => Some(numfmt::datetime_preset()),
        Style::Duration => Some(numfmt::duration_preset()),
        Style::Fraction => Some(numfmt::fraction_preset()),
        style => Some(numfmt::preset(kind(style), *decimals, *grouping, symbol)),
    }
    // Explicit, then the document's own, then the environment's — and written onto the
    // format whichever it is, so LibreOffice shows it the same way on any machine
    // (`doc/ods-format.md` §5.2).
    .map(|format| {
        format.in_locale(
            locale
                .clone()
                .or_else(|| app.locale())
                .or_else(grind_sheet::locale::from_environment),
        )
    });
    let changed = app.set_format(sheet, start, end, format).say()?;
    finish(&app, cli, file, changed > 0)
}

fn run_style(args: &verb::Style, cli: &Cli) -> Result<Report, Failure> {
    let verb::Style {
        file,
        address,
        show,
        bold,
        italic,
        underline,
        strike,
        color,
        background,
        align,
        valign,
        wrap,
        size,
        border,
        indent,
        rotate,
    } = args;
    let app = load(file, cli)?;
    if *show {
        return shown(&app, file, address, true, false);
    }
    let (sheet, start, end) = a1::resolve(&app, &a1::parse(address).say()?).say()?;
    let mut want = CellStyle {
        font_weight: bold.then(|| "bold".to_owned()),
        font_style: italic.then(|| "italic".to_owned()),
        font_size: size.clone(),
        color: color.clone(),
        background: background.clone(),
        align: align.map(|a| {
            match a {
                // §16.5: the values are relative to the writing direction.
                Align::Left => "start",
                Align::Center => "center",
                Align::Right => "end",
                Align::Justify => "justify",
            }
            .to_owned()
        }),
        vertical_align: valign.map(|v| {
            match v {
                VAlign::Top => "top",
                VAlign::Middle => "middle",
                VAlign::Bottom => "bottom",
            }
            .to_owned()
        }),
        wrap: wrap.then(|| "wrap".to_owned()),
        underline: underline.then(|| "solid".to_owned()),
        line_through: strike.then(|| "solid".to_owned()),
        indent: indent.clone(),
        rotation: rotate.clone(),
        borders: Default::default(),
    };
    want.set_border(border.clone());
    let changed = app.set_style(sheet, start, end, Some(want)).say()?;
    finish(&app, cli, file, changed > 0)
}

fn run_width(args: &verb::Width, cli: &Cli) -> Result<Report, Failure> {
    let verb::Width {
        file,
        columns,
        length,
        clear,
    } = args;
    let app = load(file, cli)?;
    let (sheet, start, end) = tracks(&app, columns)?;
    let range = start.col..end.col + 1;
    let Some(length) = length.clone().or(clear.then(String::new)) else {
        let widths = app.col_widths(sheet).say()?;
        return Ok(lines(widths.into_iter().filter_map(|(col, w)| {
            range.contains(&col).then(|| (column_name(col), w))
        })));
    };
    let changed = app
        .set_col_width(sheet, range, (!length.is_empty()).then_some(length))
        .say()?;
    finish(&app, cli, file, changed > 0)
}

fn run_height(args: &verb::Height, cli: &Cli) -> Result<Report, Failure> {
    let verb::Height {
        file,
        rows,
        length,
        clear,
    } = args;
    let app = load(file, cli)?;
    let (sheet, start, end) = tracks(&app, rows)?;
    let range = start.row..end.row + 1;
    let Some(length) = length.clone().or(clear.then(String::new)) else {
        let heights = app.row_heights(sheet).say()?;
        return Ok(lines(heights.into_iter().filter_map(|(row, h)| {
            range.contains(&row).then(|| ((row + 1).to_string(), h))
        })));
    };
    let changed = app
        .set_row_height(sheet, range, (!length.is_empty()).then_some(length))
        .say()?;
    finish(&app, cli, file, changed > 0)
}

fn run_clone_format(args: &verb::CloneFormat, cli: &Cli) -> Result<Report, Failure> {
    let verb::CloneFormat {
        file,
        source,
        target,
    } = args;
    let app = load(file, cli)?;
    let source = a1::resolve(&app, &a1::parse(source).say()?).say()?;
    let target = a1::resolve(&app, &a1::parse(target).say()?).say()?;
    let changed = app.clone_formatting(source, target).say()?;
    finish(&app, cli, file, changed > 0)
}

fn run_normalize_locale(args: &verb::NormalizeLocale, cli: &Cli) -> Result<Report, Failure> {
    let verb::NormalizeLocale { file, to, recalc } = args;
    let app = load(file, cli)?;
    let to = match to.as_deref() {
        None => None,
        Some(none) if none.eq_ignore_ascii_case("none") => Some(None),
        Some(tag) => Some(Some(locale(tag)?)),
    };
    let done = app.normalize_locale(to, mode(*recalc)).say()?;
    eprintln!("grind: {}", done.sentence(app.locale().as_ref()));
    for cell in &done.ambiguous {
        eprintln!("grind: {}", tr!("{cell} left as text", cell = cell));
    }
    finish(&app, cli, file, done.changed)
}

fn run_fit(args: &verb::Fit, cli: &Cli) -> Result<Report, Failure> {
    let verb::Fit { file, tracks } = args;
    let app = load(file, cli)?;
    let metrics = fit::measure();
    let mut changed = 0;
    match tracks {
        Some(spec) => {
            let (sheet, range, is_cols) = hide_tracks(&app, spec)?;
            let plan = if is_cols {
                let cols = grind_sheet::fit::columns_in_use(&app, sheet, range);
                fit::plan(&app, sheet, (cols, 0..0), &metrics)
            } else {
                grind_sheet::fit::Plan::rows(&app, sheet, &range)
            };
            changed += app.fit(sheet, plan).say()?;
        }
        None => {
            for sheet in 0..app.sheet_count() {
                let cols = grind_sheet::fit::all_columns(&app, sheet);
                let plan = fit::plan(&app, sheet, (cols, 0..u32::MAX), &metrics);
                changed += app.fit(sheet, plan).say()?;
            }
        }
    }
    finish(&app, cli, file, changed > 0)
}

fn run_hide(args: &verb::Hide, cli: &Cli) -> Result<Report, Failure> {
    let verb::Hide {
        file,
        tracks,
        unhide,
    } = args;
    let app = load(file, cli)?;
    let Some(spec) = tracks else {
        let mut hidden = Vec::new();
        for i in 0..app.sheet_count() {
            let name = app.sheet_name(i).unwrap_or_default();
            for col in app.hidden_cols(i).unwrap_or_default() {
                hidden.push((format!("{name}.{}", column_name(col)), "column".to_owned()));
            }
            for row in app.manually_hidden_rows(i).unwrap_or_default() {
                hidden.push((format!("{name}.{}", row + 1), "row".to_owned()));
            }
        }
        return Ok(lines(hidden.into_iter()));
    };
    let (sheet, range, is_cols) = hide_tracks(&app, spec)?;
    let changed = if is_cols {
        app.set_col_hidden(sheet, range, !unhide).say()?
    } else {
        app.set_row_hidden(sheet, range, !unhide).say()?
    };
    finish(&app, cli, file, changed > 0)
}

fn run_merge(args: &verb::Merge, cli: &Cli) -> Result<Report, Failure> {
    let verb::Merge {
        file,
        range,
        unmerge,
    } = args;
    let app = load(file, cli)?;
    let Some(range) = range else {
        let mut merged = Vec::new();
        for i in 0..app.sheet_count() {
            let name = app.sheet_name(i).unwrap_or_default();
            for (start, end) in app.merges(i).unwrap_or_default() {
                merged.push((
                    format!("{name}.{}", a1::format(None, start)),
                    a1::format(None, end),
                ));
            }
        }
        return Ok(lines(merged.into_iter()));
    };
    let (sheet, start, end) = a1::resolve(&app, &a1::parse(range).say()?).say()?;
    let changed = if *unmerge {
        app.unmerge(sheet, start, end).say()? > 0
    } else {
        app.merge(sheet, start, end).say()?
    };
    finish(&app, cli, file, changed)
}

fn run_checkbox(args: &verb::Checkbox, cli: &Cli) -> Result<Report, Failure> {
    let verb::Checkbox {
        file,
        cell,
        link,
        label,
        toggle,
        remove,
    } = args;
    let app = load(file, cli)?;
    let Some(cell) = cell else {
        let mut boxes = Vec::new();
        for i in 0..app.sheet_count() {
            let name = app.sheet_name(i).unwrap_or_default();
            for (pos, checkbox) in app.checkboxes(i).unwrap_or_default() {
                let state = match &checkbox.link {
                    Some(link) => {
                        format!("linked to {}", a1::format(link.sheet.as_deref(), link.pos))
                    }
                    None if checkbox.checked => "ticked".to_owned(),
                    None => "not ticked".to_owned(),
                };
                boxes.push((format!("{name}.{}", a1::format(None, pos)), state));
            }
        }
        return Ok(lines(boxes.into_iter()));
    };
    let (sheet, pos, _) = single(&app, cell)?;
    if *remove {
        app.set_checkbox(sheet, pos, None).say()?;
        return finish(&app, cli, file, true);
    }
    if *toggle {
        let ticked = app.toggle_checkbox(sheet, pos).say()?;
        eprintln!("grind: {}", if ticked { "ticked" } else { "not ticked" });
        return finish(&app, cli, file, true);
    }
    let link = match link {
        Some(address) => {
            let (to, at, _) = single(&app, address)?;
            Some(grind_sheet::Link {
                sheet: (to != sheet).then(|| app.sheet_name(to).unwrap_or_default()),
                pos: at,
            })
        }
        None => None,
    };
    let checkbox = grind_sheet::Checkbox {
        link,
        label: label.clone(),
        ..Default::default()
    };
    app.set_checkbox(sheet, pos, Some(checkbox)).say()?;
    finish(&app, cli, file, true)
}

fn run_comment(args: &verb::Comment, cli: &Cli) -> Result<Report, Failure> {
    let verb::Comment {
        file,
        cell,
        text,
        author,
        date,
        show,
        hide,
        remove,
    } = args;
    let app = load(file, cli)?;
    let Some(cell) = cell else {
        let mut comments = Vec::new();
        for i in 0..app.sheet_count() {
            let name = app.sheet_name(i).unwrap_or_default();
            for (pos, comment) in app.comments(i).unwrap_or_default() {
                let at = format!("{name}.{}", a1::format(None, pos));
                comments.push((at, comment_line(&comment)));
            }
        }
        return Ok(lines(comments.into_iter()));
    };
    let (sheet, pos, _) = single(&app, cell)?;
    let was = (app.comments(sheet).say()?.into_iter())
        .find(|(at, _)| *at == pos)
        .map(|(_, comment)| comment);
    if *remove {
        app.set_comment(sheet, pos, None).say()?;
        return finish(&app, cli, file, was.is_some());
    }
    let edits = text.is_some() || author.is_some() || date.is_some() || *show || *hide;
    if !edits {
        let name = app.sheet_name(sheet).unwrap_or_default();
        let at = format!("{name}.{}", a1::format(None, pos));
        let held = was.map(|comment| (at, comment_line(&comment)));
        return Ok(lines(held.into_iter()));
    }
    if was.is_none() && text.is_none() {
        return Err(tr!("{cell} has no comment: give it a text", cell = cell).into());
    }
    let mut comment = was.clone().unwrap_or_default();
    if let Some(text) = text {
        comment.text.clone_from(text);
    }
    let said = |text: &String| (!text.is_empty()).then(|| text.clone());
    if let Some(author) = author {
        comment.author = said(author);
    }
    if let Some(date) = date {
        comment.date = said(date);
    }
    comment.shown = *show || comment.shown && !*hide;
    app.set_comment(sheet, pos, Some(comment.clone())).say()?;
    finish(&app, cli, file, was != Some(comment))
}

fn run_link(args: &verb::Link, cli: &Cli) -> Result<Report, Failure> {
    let verb::Link {
        file,
        cell,
        address,
        text,
        remove,
    } = args;
    let app = load(file, cli)?;
    let only = match cell {
        Some(cell) => Some(single(&app, cell)?),
        None => None,
    };
    if let Some((sheet, pos, _)) = only
        && (*remove || address.is_some())
    {
        let was = app.can_undo();
        app.set_link(sheet, pos, address.as_deref(), text.as_deref())
            .say()?;
        return finish(&app, cli, file, app.can_undo() != was);
    }
    let mut links = Vec::new();
    for i in 0..app.sheet_count() {
        let name = app.sheet_name(i).unwrap_or_default();
        for (pos, on) in app.links(i).unwrap_or_default() {
            if only.is_some_and(|(sheet, at, _)| (sheet, at) != (i, pos)) {
                continue;
            }
            let says = app.value_text(i, pos).unwrap_or_default();
            for link in on {
                let run = says.chars().skip(link.chars.start).take(link.chars.len());
                let run: String = run.collect::<String>().replace(['\n', '\t'], " ");
                let at = format!("{name}.{}", a1::format(None, pos));
                links.push((at, format!("{run}\t{}", link.href)));
            }
        }
    }
    Ok(lines(links.into_iter()))
}

fn run_rule(args: &verb::Rule, cli: &Cli) -> Result<Report, Failure> {
    let verb::Rule {
        file,
        range,
        condition,
        remove,
        clear,
        bold,
        italic,
        underline,
        strike,
        color,
        background,
        size,
        border,
    } = args;
    let app = load(file, cli)?;
    if let Some(number) = remove {
        let sheet = match range {
            Some(spec) => a1::sheet(&app, spec)
                .or_else(|_| a1::resolve(&app, &a1::parse(spec)?).map(|(s, _, _)| s))
                .say()?,
            None => 0,
        };
        if *number == 0 {
            return Err(tr!("rules are numbered from 1").to_owned().into());
        }
        app.remove_rule(sheet, number - 1).say()?;
        return finish(&app, cli, file, true);
    }
    let (Some(range), Some(condition)) = (range, condition) else {
        if *clear && let Some(range) = range {
            let (sheet, start, end) = a1::resolve(&app, &a1::parse(range).say()?).say()?;
            let rules = app.rules(sheet).say()?;
            let kept: Vec<_> = rules
                .iter()
                .filter(|r| !r.touches(start, end))
                .cloned()
                .collect();
            let changed = kept.len() != rules.len();
            app.set_rules(sheet, kept).say()?;
            return finish(&app, cli, file, changed);
        }
        let mut listed = Vec::new();
        for i in 0..app.sheet_count() {
            let name = app.sheet_name(i).unwrap_or_default();
            for (n, rule) in app.rules(i).unwrap_or_default().iter().enumerate() {
                let ranges: Vec<String> = rule
                    .ranges
                    .iter()
                    .map(|(a, b)| {
                        if a == b {
                            a1::format(None, *a)
                        } else {
                            format!("{}:{}", a1::format(None, *a), a1::format(None, *b))
                        }
                    })
                    .collect();
                listed.push((
                    format!("{name} {}", n + 1),
                    format!(
                        "{}\t{}\t{}",
                        ranges.join(" "),
                        rule.condition,
                        rule_look(&rule.style)
                    ),
                ));
            }
        }
        return Ok(lines(listed.into_iter()));
    };
    let (sheet, start, end) = a1::resolve(&app, &a1::parse(range).say()?).say()?;
    let mut look = CellStyle {
        font_weight: bold.then(|| "bold".to_owned()),
        font_style: italic.then(|| "italic".to_owned()),
        font_size: size.clone(),
        color: color.clone(),
        background: background.clone(),
        underline: underline.then(|| "solid".to_owned()),
        line_through: strike.then(|| "solid".to_owned()),
        ..CellStyle::default()
    };
    look.set_border(border.clone());
    if look.is_plain() {
        return Err(
            tr!("a rule has to draw something: give it --background, --color, --bold, --italic, --underline, --strike, --size or --border")
                .to_owned()
                .into(),
        );
    }
    let condition = condition.trim().trim_prefix('=');
    app.add_rule(
        sheet,
        grind_sheet::rule::Rule::over(start, end, condition, look),
    )
    .say()?;
    finish(&app, cli, file, true)
}

fn run_data_bar(args: &verb::DataBar, cli: &Cli) -> Result<Report, Failure> {
    let app = load(&args.file, cli)?;
    let mut sheet = 0;
    let mut ranges = Vec::new();
    for spec in &args.ranges {
        if (args.edit.or(args.remove)).is_some()
            && let Ok(named) = a1::sheet(&app, spec)
        {
            sheet = named;
            continue;
        }
        let (on, area) = validation::cells_of(&app, sheet, spec).say()?;
        if !ranges.is_empty() && on != sheet {
            return Err(tr!("the ranges of a data bar are on one sheet")
                .to_owned()
                .into());
        }
        sheet = on;
        ranges.push(area);
    }
    let mut bars = app.bars(sheet).say()?;
    let index = match args.edit.or(args.remove) {
        Some(0) => return Err(tr!("data bars are numbered from 1").to_owned().into()),
        Some(number) if number > bars.len() => {
            return Err(tr!("no data bar {number}", number = number).into());
        }
        Some(number) => number - 1,
        None => bars.len(),
    };
    if args.remove.is_some() {
        app.remove_bar(sheet, index).say()?;
        return finish(&app, cli, &args.file, true);
    }
    if args.edit.is_none() {
        let Some((start, end)) = ranges.first() else {
            if changes(args) {
                return Err(tr!("a data bar needs a range to apply to")
                    .to_owned()
                    .into());
            }
            let mut listed = Vec::new();
            for i in 0..app.sheet_count() {
                let name = app.sheet_name(i).unwrap_or_default();
                for (n, bar) in app.bars(i).say()?.iter().enumerate() {
                    listed.push((format!("{name} {}", n + 1), bar.words()));
                }
            }
            return Ok(lines(listed.into_iter()));
        };
        let (_, color, _) = DataBar::COLORS[0];
        bars.push(DataBar::over(*start, *end, color));
    }
    let bar = &mut bars[index];
    if !ranges.is_empty() {
        bar.ranges = ranges;
    }
    if let Some(color) = &args.color {
        bar.set_color(color.as_str());
    }
    if let Some(negative) = &args.negative {
        bar.negative = (negative != "same").then(|| negative.clone());
    }
    if let Some(from) = &args.from {
        bar.ends.0 = BarEnd::read(from, BarSide::Shortest).say()?;
    }
    if let Some(to) = &args.to {
        bar.ends.1 = BarEnd::read(to, BarSide::Longest).say()?;
    }
    if let Some(axis) = args.axis.as_deref().and_then(BarAxis::named) {
        bar.axis = axis;
    }
    if let Some(color) = &args.axis_color {
        bar.axis_color = Some(color.clone());
    }
    bar.lengths.0 = args.shortest.unwrap_or(bar.lengths.0);
    bar.lengths.1 = args.longest.unwrap_or(bar.lengths.1);
    bar.gradient = (bar.gradient || args.gradient) && !args.solid;
    bar.show_value = (bar.show_value || args.number) && !args.no_number;
    if args.by_column {
        let bar = bars.remove(index);
        let mut columns = Vec::new();
        for area in &bar.ranges {
            columns.extend(grind_sheet::bar_columns(&app, sheet, *area).say()?);
        }
        let each = columns.into_iter().map(|area| DataBar {
            ranges: vec![area],
            ..bar.clone()
        });
        bars.splice(index..index, each);
    }
    let changed = bars != app.bars(sheet).say()?;
    app.set_bars(sheet, bars).say()?;
    finish(&app, cli, &args.file, changed)
}

/// Whether the flags say anything of a data bar.
fn changes(args: &verb::DataBar) -> bool {
    let words = [
        &args.color,
        &args.negative,
        &args.from,
        &args.to,
        &args.axis,
        &args.axis_color,
    ];
    words.iter().any(|word| word.is_some())
        || args.shortest.or(args.longest).is_some()
        || args.solid
        || args.gradient
        || args.no_number
        || args.number
        || args.by_column
}

fn run_validate(args: &verb::Validate, cli: &Cli) -> Result<Report, Failure> {
    let verb::Validate {
        file,
        range,
        accepts,
        error,
        error_title,
        warn,
        help_text,
        help_title,
        no_empty,
        sorted,
        no_dropdown,
        clear,
    } = args;
    let app = load(file, cli)?;
    let null_date = app.null_date();
    let area = match range {
        Some(range) => Some(validation::cells_of(&app, 0, range).say()?),
        None => None,
    };
    let accepts = accepted(&app, accepts)?;
    let (Some((sheet, (start, end))), Some(accepts)) = (area, accepts) else {
        if *clear && let Some((sheet, (start, end))) = area {
            let before = app.validations(sheet).say()?;
            app.clear_validation(sheet, start, end).say()?;
            let changed = app.validations(sheet).say()? != before;
            return finish(&app, cli, file, changed);
        }
        let mut listed = Vec::new();
        for i in 0..app.sheet_count() {
            let name = app.sheet_name(i).unwrap_or_default();
            for (n, rule) in app.validations(i).say()?.iter().enumerate() {
                if area.is_none_or(|(sheet, area)| sheet == i && rule.touches(area)) {
                    let said = validation::summary(rule, null_date);
                    listed.push((format!("{name} {}", n + 1), said));
                }
            }
        }
        return Ok(lines(listed.into_iter()));
    };
    let message = |title: &Option<String>, text: &Option<String>| validation::Message {
        title: title.clone().unwrap_or_default(),
        text: text.clone().unwrap_or_default(),
        shown: true,
    };
    let rule = validation::Validation {
        allow_empty: !no_empty,
        listing: match (no_dropdown, sorted) {
            (true, _) => validation::Listing::Hidden,
            (_, true) => validation::Listing::Sorted,
            _ => validation::Listing::Unsorted,
        },
        error: Some(message(error_title, error)),
        severity: match warn {
            true => validation::Severity::Warning,
            false => validation::Severity::Stop,
        },
        help: (help_text.is_some() || help_title.is_some()).then(|| message(help_title, help_text)),
        ..validation::Validation::over(start, end, accepts)
    };
    app.set_validation(sheet, rule).say()?;
    finish(&app, cli, file, true)
}

fn run_extract(args: &verb::Extract, cli: &Cli) -> Result<Report, Failure> {
    let verb::Extract {
        file,
        cell,
        number,
        to,
        name,
        nth,
    } = args;
    let app = load(file, cli)?;
    let (sheet, pos, _) = single(&app, cell)?;
    let (target_sheet, target, _) = single(&app, to)?;
    if target_sheet != sheet {
        return Err(tr!("{to} is on another sheet than {cell}", to = to, cell = cell).into());
    }
    app.extract_constant(sheet, pos, number, *nth, target, name)
        .say()?;
    finish(&app, cli, file, true)
}

fn run_name(args: &verb::Name, cli: &Cli) -> Result<Report, Failure> {
    let verb::Name {
        file,
        name,
        target,
        delete,
        rename,
        inline,
    } = args;
    let app = load(file, cli)?;
    if *inline {
        let rewritten = app.inline_name(name).say()?;
        eprintln!(
            "grind: {}",
            tr_n!(
                "\"{name}\" written into {count} formula and deleted; `grind sheet undo` takes it all back",
                "\"{name}\" written into {count} formulas and deleted; `grind sheet undo` takes it all back",
                rewritten,
                name = name
            )
        );
        return finish(&app, cli, file, true);
    }
    if let Some(to) = rename {
        // The count goes to stderr, as `sheet rename`'s does: stdout is the report.
        let rewritten = app.rename_name(name, to).say()?;
        if rewritten > 0 {
            eprintln!("grind: {}", renamed(rewritten, to));
        }
        return finish(&app, cli, file, true);
    }
    if *delete {
        let removed = app.clear_name(name);
        if !removed {
            return Err(tr!("no such name: {name}", name = name).into());
        }
        return finish(&app, cli, file, true);
    }
    let Some(target) = target else {
        // Reading one, which is a `get` for names and writes nothing.
        let (_, expression) = app
            .names()
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .ok_or_else(|| tr!("no such name: {name}", name = name))?;
        return Ok(Report::Text(TextReport {
            lines: vec![expression],
        }));
    };

    // Same rule as `set`: a leading `=` means a formula, anything else is an
    // address — `a1::definition`, shared with the shells so the two cannot differ.
    let expression = a1::definition(&app, target).say()?;
    app.set_name(name, &expression).say()?;
    finish(&app, cli, file, true)
}

/// What a sheet's filter compares, as `, where C > 5000`; the values it keeps are not listed.
fn conditions(app: &App, sheet: usize, filter: &grind_sheet::Filter) -> String {
    let shown = filter.when.keys().filter_map(|field| {
        let list = app.filter_list(sheet, *field).ok()??;
        let column = column_name(filter.column(*field));
        Some(format!("{column} {}", list.typed()))
    });
    let shown: Vec<String> = shown.collect();
    if shown.is_empty() {
        return String::new();
    }
    format!(", where {}", shown.join(", "))
}

fn run_filter(args: &verb::Filter, cli: &Cli) -> Result<Report, Failure> {
    let verb::Filter {
        file,
        range,
        keep,
        clear,
        no_header,
    } = args;
    let app = load(file, cli)?;
    let Some(range) = range else {
        if *clear {
            app.set_filter(0, None).say()?;
            return finish(&app, cli, file, true);
        }
        // Reading: what each sheet filters, and what that hides. 1-based rows,
        // since this is a person reading.
        return Ok(lines((0..app.sheet_count()).filter_map(|i| {
            let filter = app.filter(i).ok()??;
            let hidden = app.hidden_rows(i).unwrap_or_default();
            let name = app.sheet_name(i).unwrap_or_default();
            let rows: Vec<String> = hidden.iter().map(|r| (r + 1).to_string()).collect();
            Some((
                format!(
                    "{}:{}",
                    a1::format(Some(&name), filter.start),
                    a1::format(None, filter.end)
                ),
                format!("hides {}{}", rows.join(","), conditions(&app, i, &filter)),
            ))
        })));
    };
    let (sheet, start, end) = a1::resolve(&app, &a1::parse(range).say()?).say()?;
    if *clear {
        app.set_filter(sheet, None).say()?;
        return finish(&app, cli, file, true);
    }
    let mut filter = grind_sheet::Filter::new(
        // The name LibreOffice gives an autofilter nobody named.
        "__Anonymous_Sheet_DB__0",
        start,
        end,
    );
    filter.contains_header = !no_header;
    for item in keep {
        let operator = item.find(['=', '<', '>']);
        let (column, value) = operator
            .and_then(|at| item.split_at_checked(at))
            .ok_or_else(|| {
                tr!(
                    "{item}: expected COLUMN=VALUE or COLUMN>NUMBER",
                    item = item
                )
            })?;
        let (_, at, _) = single(&app, &format!("{column}1"))?;
        if at.col < start.col || at.col > end.col {
            return Err(tr!(
                "{column} is outside {range}",
                column = column,
                range = range
            )
            .into());
        }
        let field = at.col - start.col;
        if let Some(text) = value.strip_prefix('=') {
            filter
                .keep
                .entry(field)
                .or_default()
                .insert(text.to_owned());
            continue;
        }
        let condition =
            Condition::read(value, app.locale().as_ref(), app.null_date()).ok_or_else(|| {
                tr!(
                    "{item}: expected a number after the comparison",
                    item = item
                )
            })?;
        let mut tests = (filter.when.get(&field)).map_or_default(|when| when.tests().to_vec());
        tests.extend(condition.tests());
        filter
            .when
            .extend(Condition::new(tests).map(|when| (field, when)));
    }
    // What a column nobody named keeps by and grind does not read is not dropped in silence.
    if let Some(held) = app.filter(sheet).say()? {
        let columns = held.unread.iter().map(|field| held.column(*field));
        let fields = columns.filter_map(|col| col.checked_sub(start.col));
        let unnamed = fields.filter(|field| !filter.is_filtered(*field));
        let unnamed: Vec<u32> = unnamed.collect();
        filter.unread.extend(unnamed);
    }
    app.set_filter(sheet, Some(filter)).say()?;
    finish(&app, cli, file, true)
}

fn run_format_table(args: &verb::FormatTable, cli: &Cli) -> Result<Report, Failure> {
    let verb::FormatTable {
        file,
        range,
        no_header,
        totals,
        name,
    } = args;
    let app = load(file, cli)?;
    let (sheet, start, end) = a1::resolve(&app, &a1::parse(range).say()?).say()?;
    // `--totals` with no value is a sum, `--totals average` names another aggregate, and
    // no flag is no totals row (clap's `default_missing_value`).
    let options = grind_sheet::TableOptions {
        header: !no_header,
        totals: *totals,
        name: name.clone(),
    };
    let settled = app.format_table(sheet, start, end, options).say()?;
    eprintln!("grind: {}", tr!("named \"{settled}\"", settled = settled));
    finish(&app, cli, file, true)
}

fn run_add(args: &verb::Add, cli: &Cli) -> Result<Report, Failure> {
    let verb::Add { file, name } = args;
    let app = load(file, cli)?;
    let name = name.clone().unwrap_or_else(|| app.fresh_sheet_name());
    app.add_sheet(&name).say()?;
    finish(&app, cli, file, true)
}

fn run_move(args: &verb::Move, cli: &Cli) -> Result<Report, Failure> {
    let verb::Move {
        file,
        sheet,
        position,
    } = args;
    let app = load(file, cli)?;
    let index = a1::sheet(&app, sheet).say()?;
    let Some(to) = position.checked_sub(1).filter(|&to| to < app.sheet_count()) else {
        return Err(tr!(
            "position {position} is not among the {count} sheets",
            position = position,
            count = app.sheet_count()
        )
        .into());
    };
    app.move_sheet(index, to).say()?;
    finish(&app, cli, file, index != to)
}

fn run_rename(args: &verb::Rename, cli: &Cli) -> Result<Report, Failure> {
    let verb::Rename { file, sheet, name } = args;
    let app = load(file, cli)?;
    let index = a1::sheet(&app, sheet).say()?;
    // A rename carries every formula, named expression and chart range that named the old
    // sheet, in one undo step. Said on stderr, like the staleness warning: stdout is the
    // report a script parses.
    let rewritten = app.rename_sheet(index, name).say()?;
    if rewritten > 0 {
        eprintln!("grind: {}", renamed(rewritten, name));
    }
    finish(&app, cli, file, true)
}

fn run_freeze(args: &verb::Freeze, cli: &Cli) -> Result<Report, Failure> {
    let verb::Freeze { file, at } = args;
    let app = load(file, cli)?;
    let Some(at) = at else {
        let frozen = (0..app.sheet_count()).filter_map(|i| {
            let (rows, cols) = app.frozen(i).ok()?;
            ((rows, cols) != (0, 0)).then(|| {
                let name = app.sheet_name(i).unwrap_or_default();
                (name, a1::format(None, Pos::new(rows, cols)))
            })
        });
        return Ok(lines(frozen));
    };
    let (sheet, start, _) = a1::parse(at).and_then(|r| a1::resolve(&app, &r)).say()?;
    let changed = app.frozen(sheet).say()? != (start.row, start.col);
    app.set_frozen(sheet, start.row, start.col).say()?;
    finish(&app, cli, file, changed)
}

fn run_print_range(args: &verb::PrintRange, cli: &Cli) -> Result<Report, Failure> {
    let verb::PrintRange {
        file,
        ranges,
        clear,
    } = args;
    let app = load(file, cli)?;
    if let Some(name) = clear {
        let sheet = a1::sheet(&app, name).say()?;
        let changed = app.set_print_ranges(sheet, Vec::new()).say()?;
        return finish(&app, cli, file, changed);
    }
    let mut asked = Vec::new();
    for range in ranges {
        let range = a1::parse(range).and_then(|r| a1::resolve_whole(&app, &r));
        asked.push(range.say()?);
    }
    let Some(&(sheet, ..)) = asked.first() else {
        return Ok(printed(&app, |print| {
            let ranges = print.ranges.iter();
            ranges.map(|&(a, b)| a1::range(a, b)).collect()
        }));
    };
    if asked.iter().any(|&(other, ..)| other != sheet) {
        return Err(tr!("those ranges are on two sheets; set each sheet's by itself").into());
    }
    let ranges = asked.into_iter().map(|(_, start, end)| (start, end));
    let changed = app.set_print_ranges(sheet, ranges.collect()).say()?;
    finish(&app, cli, file, changed)
}

fn run_print_repeat(args: &verb::PrintRepeat, cli: &Cli) -> Result<Report, Failure> {
    let verb::PrintRepeat {
        file,
        tracks,
        clear,
    } = args;
    let app = load(file, cli)?;
    if let Some(name) = clear {
        let sheet = a1::sheet(&app, name).say()?;
        let changed = grind_sheet::verbs::clear_print_repeat(&app, sheet).say()?;
        return finish(&app, cli, file, changed);
    }
    let Some(tracks) = tracks else {
        return Ok(printed(&app, |print| {
            let last = (grind_sheet::MAX_ROWS - 1, grind_sheet::MAX_COLS - 1);
            let rows = print.repeat_rows;
            let rows = rows.map(|(a, b)| a1::range(Pos::new(a, 0), Pos::new(b, last.1)));
            let cols = print.repeat_cols;
            let cols = cols.map(|(a, b)| a1::range(Pos::new(0, a), Pos::new(last.0, b)));
            rows.into_iter().chain(cols).collect()
        }));
    };
    let (sheet, range, is_cols) = hide_tracks(&app, tracks)?;
    let run = Some((range.start, range.end - 1));
    let changed = if is_cols {
        app.set_repeated_cols(sheet, run).say()?
    } else {
        app.set_repeated_rows(sheet, run).say()?
    };
    finish(&app, cli, file, changed)
}

fn run_hide_sheet(args: &verb::HideSheet, cli: &Cli) -> Result<Report, Failure> {
    let verb::HideSheet {
        file,
        sheet,
        unhide,
    } = args;
    let app = load(file, cli)?;
    let Some(sheet) = sheet else {
        let hidden = (0..app.sheet_count())
            .filter(|&i| app.sheet_hidden(i).unwrap_or(false))
            .map(|i| (app.sheet_name(i).unwrap_or_default(), "hidden".to_owned()));
        return Ok(lines(hidden));
    };
    let index = a1::sheet(&app, sheet).say()?;
    let changed = app.sheet_hidden(index).say()? == *unhide;
    app.set_sheet_hidden(index, !unhide).say()?;
    finish(&app, cli, file, changed)
}

fn run_remove(args: &verb::Remove, cli: &Cli) -> Result<Report, Failure> {
    let verb::Remove { file, sheet } = args;
    let app = load(file, cli)?;
    let index = a1::sheet(&app, sheet).say()?;
    app.remove_sheet(index).say()?;
    finish(&app, cli, file, true)
}

fn run_recalc(args: &verb::Recalc, cli: &Cli) -> Result<Report, Failure> {
    let verb::Recalc { file } = args;
    let app = load(file, cli)?;
    let recalc = app.recalc().say()?;
    // To stderr, so the warning cannot corrupt parseable output. A document using a
    // function grind does not implement loses a good cached value to #NAME? here, and
    // saying so is the difference between a recalculation and silent data loss. `sheet
    // undo` is the way back.
    if recalc.spoiled > 0 {
        eprintln!(
            "grind: {}",
            tr_n!(
                "{count} cell became an error — a function grind does not have; undo to restore, or see `grind sheet functions`",
                "{count} cells became errors — a function grind does not have; undo to restore, or see `grind sheet functions`",
                recalc.spoiled
            )
        );
    }
    finish(&app, cli, file, recalc.changed > 0)
}

fn run_undo(args: &verb::Undo, cli: &Cli) -> Result<Report, Failure> {
    let verb::Undo { file } = args;
    let app = load(file, cli)?;
    require_session(cli, "undo")?;
    let changed = app.undo();
    finish(&app, cli, file, changed)
}

fn run_redo(args: &verb::Redo, cli: &Cli) -> Result<Report, Failure> {
    let verb::Redo { file } = args;
    let app = load(file, cli)?;
    require_session(cli, "redo")?;
    let changed = app.redo();
    finish(&app, cli, file, changed)
}

fn run_fmt(args: &verb::Fmt) -> Result<Report, Failure> {
    let verb::Fmt {
        formula,
        display,
        from_display,
        friendly,
        inline,
    } = args;
    use grind_sheet::formula::display;
    let line = match (display, from_display, friendly) {
        (true, _, _) => display::to_display(formula).say()?,
        (_, true, _) => display::from_display(formula).say()?,
        (_, _, true) if *inline => grind_sheet::formula::friendly::explain_inline(formula).say()?,
        (_, _, true) => grind_sheet::formula::friendly::explain(formula).say()?,
        _ => format!("={}", grind_sheet::formula::parse::parse(formula).say()?),
    };
    Ok(Report::Text(TextReport { lines: vec![line] }))
}

fn run_spell(args: &verb::Spell, cli: &Cli) -> Result<Report, Failure> {
    let verb::Spell {
        file,
        range,
        sheet,
        language,
        suggest,
        add,
    } = args;
    if let Some(word) = add {
        let path = grind_spell::personal::add(word).map_err(|e| e.to_string())?;
        return text_lines(vec![format!("{word}\t{}", path.display())]);
    }
    let file = file.as_deref().expect("clap requires a file without --add");
    let app = load(file, cli)?;
    let named = match language.as_deref() {
        Some(tag) => Some(spell_language(tag)?),
        None => match grind_spell::preference::load(DocumentKind::Spreadsheet) {
            grind_spell::Setting::In(language) => Some(language),
            _ => None,
        },
    };
    let (choice, _) = grind_spell::attach(&app, named).map_err(|e| e.to_string())?;
    eprintln!(
        "grind: {}",
        tr!("checking in {language}", language = choice.describe())
    );
    let mut only = match sheet {
        Some(name) => Some(a1::sheet(&app, name).say()?),
        None => None,
    };
    let mut within = None;
    if let Some(range) = range {
        let reference = a1::parse(range).say()?;
        let (on, start, end) = a1::resolve(&app, &reference).say()?;
        // A qualified range names its own sheet; an unqualified one is on each checked.
        if reference.start.sheet.is_some() {
            if only.is_some_and(|only| only != on) {
                return Err(tr!("{range} is not on the sheet --sheet names", range = range).into());
            }
            only = Some(on);
        }
        within = Some((start, end));
    }
    let mut lines = Vec::new();
    for wrong in app.misspellings(only, within).say()? {
        let name = app.sheet_name(wrong.sheet).say()?;
        let mut line = format!("{}\t{}\t{}", wrong.address(&name), wrong.offset, wrong.word);
        if *suggest {
            line.push('\t');
            line.push_str(&app.suggest(&wrong.word).join(", "));
        }
        lines.push(line);
    }
    text_lines(lines)
}

fn run_correct(args: &verb::Correct, cli: &Cli) -> Result<Report, Failure> {
    let verb::Correct {
        file,
        address,
        word,
        with,
        at,
    } = args;
    let app = load(file, cli)?;
    let reference = a1::parse(address).say()?;
    if !a1::is_single(&reference) {
        return Err(tr!(
            "{address}: correct takes one cell, not a range",
            address = address
        )
        .into());
    }
    let (sheet, pos, _) = a1::resolve(&app, &reference).say()?;
    let offset = if let Some(offset) = at {
        *offset
    } else {
        // The first time the word occurs *as a word*: `recieve` in `recieved` is not it.
        let text = app.input_text(sheet, pos).say()?;
        let chars: Vec<char> = text.chars().collect();
        grind_core::spell::words(&text)
            .into_iter()
            .find(|range| chars[range.clone()].iter().collect::<String>() == *word)
            .map(|range| range.start)
            .ok_or_else(|| {
                tr!(
                    "{address} has no word \"{word}\"",
                    address = address,
                    word = word
                )
            })?
    };
    app.correct(sheet, pos, offset, word, with).say()?;
    finish(&app, cli, file, word != with)
}

fn run_find(args: &verb::Find, cli: &Cli) -> Result<Report, Failure> {
    let verb::Find {
        file,
        needle,
        search,
    } = args;
    let app = load(file, cli)?;
    let search = search.resolve(&app, needle)?;
    let hits = app.find(&search).say()?;
    Ok(Report::Text(TextReport {
        lines: hits
            .iter()
            .map(|hit| format!("{}\t{}", hit.address(), hit.text))
            .collect(),
    }))
}

fn run_replace(args: &verb::Replace, cli: &Cli) -> Result<Report, Failure> {
    let verb::Replace {
        file,
        needle,
        replacement,
        search,
        recalc,
    } = args;
    let app = load(file, cli)?;
    let search = search.resolve(&app, needle)?;
    let done = app.replace(&search, replacement, mode(*recalc)).say()?;
    for (hit, reason) in &done.refused {
        eprintln!(
            "grind: {}",
            tr!(
                "{cell} left as it was — the formula would not parse: {reason}",
                cell = hit.address(),
                reason = reason
            )
        );
    }
    finish(&app, cli, file, done.cells > 0)
}

fn run_calculations(args: &verb::Calculations, cli: &Cli) -> Result<Report, Failure> {
    let verb::Calculations { file, filter } = args;
    let app = load(file, cli)?;
    let needle = filter.as_deref().unwrap_or_default();
    let found: Vec<_> = app
        .calculations()
        .into_iter()
        .filter(|calc| calc.matches(needle))
        .collect();
    let mut lines: Vec<String> = found
        .iter()
        .map(|calc| {
            format!(
                "{}\t{}\t{}\t{}",
                calc.address(),
                calc.formula,
                calc.value,
                calc.functions.join(" ")
            )
        })
        .collect();
    let tally = grind_sheet::function_tally(&found);
    let counted = match found.len() {
        1 => "1 calculation".to_owned(),
        n => format!("{n} calculations"),
    };
    let summary = if tally.is_empty() {
        counted
    } else {
        format!(
            "{counted} — {}",
            tally
                .iter()
                .map(|(name, count)| format!("{name} ×{count}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    lines.push(summary);
    Ok(Report::Text(TextReport { lines }))
}

fn run_functions(args: &verb::Functions) -> Result<Report, Failure> {
    let verb::Functions { long, filter } = args;
    use grind_sheet::formula::{friendly, funcs};
    let matches = |name: &str| {
        filter
            .as_ref()
            .is_none_or(|f| name.to_uppercase().contains(&f.to_uppercase()))
    };
    // The catalog is what a GUI's autocomplete offers, so the two cannot disagree.
    let mut functions: Vec<report::FunctionReport> = funcs::catalog()
        .iter()
        .filter(|info| matches(info.name))
        .map(|info| report::FunctionReport {
            name: info.name,
            syntax: info.signature,
            // The alias is the head: `Present Value(Rate; Number Of Periods; …)`.
            call: friendly::signature(info.name).map_or_else(
                || info.name.to_owned(),
                |(head, params)| format!("{head}({})", params.join("; ")),
            ),
            category: funcs::category(info),
            summary: info.brief,
            section: info.section,
        })
        .collect();
    functions.sort_by_key(|f| f.name);
    // Not "146 of 110": the Small Group is the conformance claim and the functions
    // moved in beside it are counted apart, or the line reads as broken arithmetic.
    let coverage = filter.is_none().then(|| {
        let beyond = funcs::beyond_small_group();
        let mut line = format!(
            "{} of the Small Group's {}",
            funcs::implemented().len() - beyond.len(),
            funcs::SMALL_GROUP
        );
        if !beyond.is_empty() {
            let _ = write!(
                line,
                " — plus {} beyond it: {}",
                beyond.len(),
                beyond.join(", ")
            );
        }
        line
    });
    Ok(Report::Functions(report::FunctionsReport {
        functions,
        coverage,
        long: *long,
    }))
}

fn run_chart_add(args: &verb::ChartAdd, cli: &Cli) -> Result<Report, Failure> {
    let verb::ChartAdd {
        file,
        from,
        r#type,
        categories,
        series,
        clockwise,
        reversed,
        title,
        legend,
        sheet,
        x,
        y,
        width,
        height,
        x_axis_label,
        y_axis_label,
        x_tick_labels,
        y_tick_labels,
        x_gridlines,
        y_gridlines,
        y_min,
        y_max,
        y_log,
    } = args;
    let app = load(file, cli)?;
    let sheet_index = chart_sheet(&app, sheet.as_deref())?;
    let mut spec = if let Some(range) = from {
        let qualified = grind_sheet::chart::parse_range(&app, sheet_index, range).say()?;
        let (on, start, end) = grind_sheet::chart::resolve_range(&app, &qualified).say()?;
        let guessed = app.suggest_chart(on, start, end, None).say()?;
        if guessed.spec.series.is_empty() && series.is_empty() {
            return Err(tr!("nothing in {range} is a number to chart", range = range).into());
        }
        guessed.spec
    } else {
        if series.is_empty() {
            return Err(tr!("give the chart a --series, or a table --from")
                .to_owned()
                .into());
        }
        grind_sheet::ChartSpec::new(r#type.map_or(grind_sheet::ChartKind::Bar, Into::into))
    };
    if let Some(kind) = r#type {
        spec.kind = (*kind).into();
    }
    if let Some(range) = categories {
        spec.categories = (!range.is_empty()).then(|| range.clone());
    }
    if !series.is_empty() {
        spec.series = split_series(series);
    }
    if let Some(clockwise) = clockwise {
        spec.clockwise = *clockwise;
    }
    if let Some(reversed) = reversed {
        spec.reversed = *reversed;
    }
    if let Some(title) = title {
        spec.title = Some(title.clone());
    }
    // Asked of the spec as it finally stands, since `--series` may have changed how
    // many things there are to tell apart.
    spec.legend = match legend {
        Some(legend) => (*legend).into(),
        None => spec.default_legend(),
    };
    spec.x_axis = axis(
        Some(&spec.x_axis),
        x_axis_label.as_deref(),
        *x_tick_labels,
        *x_gridlines,
    );
    spec.y_axis = scaled(
        axis(
            Some(&spec.y_axis),
            y_axis_label.as_deref(),
            *y_tick_labels,
            *y_gridlines,
        ),
        *y_min,
        *y_max,
        *y_log,
    );
    app.add_chart(sheet_index, &spec, x, y, width, height)
        .say()?;
    finish(&app, cli, file, true)
}

fn run_chart_edit(args: &verb::ChartEdit, cli: &Cli) -> Result<Report, Failure> {
    let verb::ChartEdit {
        file,
        index,
        sheet,
        r#type,
        categories,
        series,
        clockwise,
        reversed,
        title,
        legend,
        x_axis_label,
        y_axis_label,
        x_tick_labels,
        y_tick_labels,
        x_gridlines,
        y_gridlines,
        y_min,
        y_max,
        y_log,
    } = args;
    let app = load(file, cli)?;
    let sheet_index = chart_sheet(&app, sheet.as_deref())?;
    let charts = app.charts(sheet_index).say()?;
    let chart = charts.get(*index).ok_or_else(|| {
        tr!(
            "sheet {sheet} has no chart {index}",
            sheet = sheet_index,
            index = index
        )
    })?;
    // Nothing given keeps what is there — including the series, which are handed back
    // as the resolved addresses they already are and re-resolve to themselves.
    let mut spec = grind_sheet::ChartSpec::of(chart);
    if let Some(kind) = r#type {
        spec.kind = (*kind).into();
    }
    if !series.is_empty() {
        spec.series = split_series(series);
    }
    match categories {
        Some(range) if range.is_empty() => spec.categories = None,
        Some(range) => spec.categories = Some(range.clone()),
        None => {}
    }
    if let Some(clockwise) = clockwise {
        spec.clockwise = *clockwise;
    }
    if let Some(reversed) = reversed {
        spec.reversed = *reversed;
    }
    if let Some(title) = title {
        // `App::edit_chart` reads an empty title as none.
        spec.title = Some(title.clone());
    }
    if let Some(legend) = legend {
        spec.legend = (*legend).into();
    }
    spec.x_axis = axis(
        Some(&chart.x_axis),
        x_axis_label.as_deref(),
        *x_tick_labels,
        *x_gridlines,
    );
    spec.y_axis = scaled(
        axis(
            Some(&chart.y_axis),
            y_axis_label.as_deref(),
            *y_tick_labels,
            *y_gridlines,
        ),
        *y_min,
        *y_max,
        *y_log,
    );
    app.edit_chart(sheet_index, *index, &spec).say()?;
    finish(&app, cli, file, true)
}

fn run_chart_list(args: &verb::ChartList, cli: &Cli) -> Result<Report, Failure> {
    let verb::ChartList { file, sheet } = args;
    let app = load(file, cli)?;
    let sheet_index = chart_sheet(&app, sheet.as_deref())?;
    let charts = app.charts(sheet_index).say()?;
    let lines = charts
        .iter()
        .enumerate()
        .map(|(i, chart)| {
            let series = chart
                .series
                .iter()
                .map(|s| s.values.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{i}\t{:?}\t{}\t{series}\t{}\t{}",
                chart.kind,
                chart.categories.as_deref().unwrap_or("-"),
                axes(chart),
                dress(chart)
            )
        })
        .collect();
    Ok(Report::Text(TextReport { lines }))
}

fn run_inspect(args: &verb::Inspect, cli: &Cli) -> Result<Report, Failure> {
    let verb::Inspect {
        file,
        range,
        chart,
        sheet,
    } = args;
    let app = load(file, cli)?;
    let seen = match (range, chart) {
        (_, Some(index)) => {
            let sheet = chart_sheet(&app, sheet.as_deref())?;
            grind_sheet::inspect::chart(&app, sheet, *index)
                .ok_or_else(|| tr!("there is no chart {index} on that sheet", index = index))?
        }
        (Some(range), None) => {
            let reference = a1::parse(range).say()?;
            let (sheet, start, mut end) = a1::resolve(&app, &reference).say()?;
            // A whole column or row is selected to the sheet's edge, as a header click
            // selects it, not only as far as the cells are used.
            let last = reference.end.as_ref().unwrap_or(&reference.start);
            if last.row.is_none() {
                end.row = grind_sheet::MAX_ROWS - 1;
            }
            if last.col.is_none() {
                end.col = grind_sheet::MAX_COLS - 1;
            }
            let selection = grind_sheet::nav::Selection {
                anchor: start,
                active: end,
            };
            grind_sheet::inspect::cells(&app, sheet, selection)
        }
        (None, None) => return Err(tr!("name a range or a chart").to_owned().into()),
    };
    Ok(lines(inspection(&app, &seen).into_iter()))
}

fn run_dependencies(args: &verb::Dependencies, cli: &Cli) -> Result<Report, Failure> {
    let verb::Dependencies { file, cell, depth } = args;
    let app = load(file, cli)?;
    let (sheet, pos, _) = single(&app, cell)?;
    let found = app.dependencies(sheet, pos, *depth).say()?;
    Ok(Report::Dependencies(dependencies(
        &app, sheet, pos, &found,
    )?))
}

fn run_chart_remove(args: &verb::ChartRemove, cli: &Cli) -> Result<Report, Failure> {
    let verb::ChartRemove { file, index, sheet } = args;
    let app = load(file, cli)?;
    let sheet_index = chart_sheet(&app, sheet.as_deref())?;
    app.remove_chart(sheet_index, *index).say()?;
    finish(&app, cli, file, true)
}

fn run_chart_export(args: &verb::ChartExport, cli: &Cli) -> Result<Report, Failure> {
    let verb::ChartExport {
        file,
        index,
        out,
        sheet,
    } = args;
    let app = load(file, cli)?;
    let sheet_index = chart_sheet(&app, sheet.as_deref())?;
    let fonts = grind_print::Fonts::bundled();
    let name = out.to_string_lossy();
    let bytes = grind_print::export_chart(&app, sheet_index, *index, &name, fonts)?;
    crate::write::bytes(out, bytes)?;
    text_lines(vec![show_path(out)])
}

fn run_export_pdf(args: &verb::ExportPdf, cli: &Cli) -> Result<Report, Failure> {
    let verb::ExportPdf {
        file,
        out,
        sheet,
        paper,
        title,
        bundled_fonts,
        without_properties,
        strict,
    } = args;
    let (app, import) = load_to_export(file, Some(out), *strict, cli)?;
    let only = sheet.as_deref().map(|name| a1::sheet(&app, name));
    let only = only.transpose().say()?;
    let title = title.clone().or_else(|| {
        file.file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
    });
    let options = grind_print::Options {
        paper: *paper,
        title,
        properties: pdf_properties(*without_properties),
    };
    let fonts = if *bundled_fonts {
        grind_print::Fonts::bundled()
    } else {
        grind_print::fonts_for_sheets(&app)
    };
    let (bytes, report) = grind_print::export_sheets(&app, fonts, &options, only)?;
    crate::write::bytes(out, &bytes)?;
    Ok(Report::Pdf(report::PdfReport::new(show_path(out), &report)).with(import))
}

fn run_chart_reshape(args: &verb::ChartReshape, cli: &Cli) -> Result<Report, Failure> {
    let verb::ChartReshape {
        file,
        index,
        x,
        y,
        width,
        height,
        sheet,
    } = args;
    let app = load(file, cli)?;
    let sheet_index = chart_sheet(&app, sheet.as_deref())?;
    app.reshape_chart(sheet_index, *index, x, y, width, height)
        .say()?;
    finish(&app, cli, file, true)
}

fn run_chart_style(args: &verb::ChartStyle, cli: &Cli) -> Result<Report, Failure> {
    let verb::ChartStyle {
        file,
        index,
        sheet,
        x_axis_label,
        y_axis_label,
        x_tick_labels,
        y_tick_labels,
        x_gridlines,
        y_gridlines,
        y_min,
        y_max,
        y_log,
        series_color,
        point_color,
    } = args;
    let app = load(file, cli)?;
    let sheet_index = chart_sheet(&app, sheet.as_deref())?;
    let charts = app.charts(sheet_index).say()?;
    let chart = charts.get(*index).ok_or_else(|| {
        tr!(
            "sheet {sheet} has no chart {index}",
            sheet = sheet_index,
            index = index
        )
    })?;
    let mut series = chart.series.clone();
    for entry in series_color {
        let (n, hex) = entry
            .split_once('=')
            .ok_or_else(|| tr!("{entry}: expected SERIES=COLOR", entry = entry))?;
        let n: usize = n
            .parse()
            .map_err(|_| tr!("{entry}: expected a series index", entry = entry))?;
        let s = series
            .get_mut(n)
            .ok_or_else(|| tr!("{entry}: the chart has no series {n}", entry = entry, n = n))?;
        s.color = if hex.is_empty() {
            None
        } else {
            Some(style::color(hex)?)
        };
    }
    for entry in point_color {
        let (pos, hex) = entry
            .split_once('=')
            .ok_or_else(|| tr!("{entry}: expected SERIES.POINT=COLOR", entry = entry))?;
        let (n, p) = pos
            .split_once('.')
            .ok_or_else(|| tr!("{entry}: expected SERIES.POINT=COLOR", entry = entry))?;
        let n: usize = n
            .parse()
            .map_err(|_| tr!("{entry}: expected a series index", entry = entry))?;
        let p: usize = p
            .parse()
            .map_err(|_| tr!("{entry}: expected a point index", entry = entry))?;
        let s = series
            .get_mut(n)
            .ok_or_else(|| tr!("{entry}: the chart has no series {n}", entry = entry, n = n))?;
        if hex.is_empty() {
            if p < s.point_colors.len() {
                s.point_colors[p] = None;
            }
        } else {
            if s.point_colors.len() <= p {
                s.point_colors.resize(p + 1, None);
            }
            s.point_colors[p] = Some(style::color(hex)?);
        }
    }
    app.set_chart_style(
        sheet_index,
        *index,
        axis(
            Some(&chart.x_axis),
            x_axis_label.as_deref(),
            *x_tick_labels,
            *x_gridlines,
        ),
        scaled(
            axis(
                Some(&chart.y_axis),
                y_axis_label.as_deref(),
                *y_tick_labels,
                *y_gridlines,
            ),
            *y_min,
            *y_max,
            *y_log,
        ),
        series,
    )
    .say()?;
    finish(&app, cli, file, true)
}

fn chart_sheet(app: &App, name: Option<&str>) -> Result<usize, String> {
    match name {
        Some(name) => a1::sheet(app, name).say(),
        None => Ok(0),
    }
}

/// One axis' worth of flags, resolved against what the chart already carries — `current` is
/// `None` for `chart-add`, where there is nothing to keep and an omitted flag means the
/// default. A title given as the empty string clears it, the same convention every other
/// "unset it" flag in this CLI uses.
fn axis(
    current: Option<&grind_sheet::ChartAxis>,
    label: Option<&str>,
    tick_labels: Option<bool>,
    gridlines: Option<bool>,
) -> grind_sheet::ChartAxis {
    let mut axis = current.cloned().unwrap_or_default();
    if let Some(label) = label {
        axis.label = (!label.is_empty()).then(|| label.to_owned());
    }
    if let Some(show) = tick_labels {
        axis.tick_labels = show;
    }
    if let Some(show) = gridlines {
        axis.gridlines = show;
    }
    axis
}

/// The value axis with what `--y-min`, `--y-max` and `--y-log` say about its scale.
fn scaled(
    mut axis: grind_sheet::ChartAxis,
    min: Option<ScaleEnd>,
    max: Option<ScaleEnd>,
    log: Option<bool>,
) -> grind_sheet::ChartAxis {
    if let Some(ScaleEnd(min)) = min {
        axis.scale.min = min;
    }
    if let Some(ScaleEnd(max)) = max {
        axis.scale.max = max;
    }
    if let Some(log) = log {
        axis.scale.log = log;
    }
    axis
}

/// `chart-list`'s last column: the chart's own title, its legend's position and its direction —
/// `title:Q1 legend:end reversed`, or `-` for a chart with none of them.
fn dress(chart: &grind_sheet::Chart) -> String {
    let mut parts = Vec::new();
    if let Some(title) = &chart.title {
        parts.push(format!("title:{title}"));
    }
    if let Some(legend) = chart.legend {
        parts.push(format!("legend:{}", legend.token()));
    }
    if chart.kind == grind_sheet::ChartKind::Pie {
        parts.push(
            if chart.clockwise {
                "clockwise"
            } else {
                "counter-clockwise"
            }
            .to_owned(),
        );
    }
    if chart.reversed && chart.kind != grind_sheet::ChartKind::Pie {
        parts.push("reversed".to_owned());
    }
    let scale = chart.y_axis.scale.summary();
    if !scale.is_empty() && chart.kind != grind_sheet::ChartKind::Pie {
        parts.push(scale);
    }
    if parts.is_empty() {
        "-".to_owned()
    } else {
        parts.join(" ")
    }
}

/// A chart's two axes, for one column of `chart-list` — the title if it has one, then a letter
/// per thing switched on, so a chart that carries nothing prints `-` rather than a blank.
fn axes(chart: &grind_sheet::Chart) -> String {
    let one = |name: &str, axis: &grind_sheet::ChartAxis| {
        let mut flags = String::new();
        if axis.tick_labels {
            flags.push('t');
        }
        if axis.gridlines {
            flags.push('g');
        }
        match (&axis.label, flags.is_empty()) {
            (None, true) => String::new(),
            (None, false) => format!("{name}:{flags}"),
            (Some(label), true) => format!("{name}:{label}"),
            (Some(label), false) => format!("{name}:{label}:{flags}"),
        }
    };
    let both = [one("x", &chart.x_axis), one("y", &chart.y_axis)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if both.is_empty() {
        "-".to_owned()
    } else {
        both
    }
}

/// `--series RANGE[=LABEL]`, split into the pair `App` takes — `chart-add` and `chart-edit`
/// spell a series the same way, so they split one the same way too.
fn split_series(series: &[String]) -> Vec<(String, Option<String>)> {
    series
        .iter()
        .map(|s| match s.split_once('=') {
            Some((values, label)) => (values.to_owned(), Some(label.to_owned())),
            None => (s.clone(), None),
        })
        .collect()
}

// --- helpers ---

/// A core error reaching the user as text.
///
/// The CLI's own failures are already strings — a bad flag, a file that exists — so this is
/// the one adapter between the two, rather than a closure at every call site.
/// `eval --pretty --trace`: the laid-out formula with each line's answer in a column — the
/// outermost node starting on that line (`Trace::by_line`), and nothing for a closing bracket.
fn laid_out(
    app: &App,
    sheet: usize,
    pos: Pos,
    laid: &str,
    overlay: &grind_sheet::formula::trace::Overlay,
) -> Result<Vec<String>, String> {
    let trace = app.trace(sheet, pos, laid, overlay).say()?;
    let sheets: Vec<String> = (0..).map_while(|i| app.sheet_name(i).ok()).collect();
    let width = laid.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    Ok(laid
        .lines()
        .zip(trace.by_line(laid))
        .map(|(line, node)| match node {
            Some(node) => {
                let pad = width - line.chars().count();
                format!(
                    "{line}{}  {}",
                    " ".repeat(pad),
                    node.came_to.spelled(&sheets, sheet)
                )
            }
            None => line.to_owned(),
        })
        .collect())
}

/// `eval --trace`: the formula in display syntax, one sub-expression a line indented by its
/// depth, and each one's answer in a column — `App::trace`, read top to bottom.
/// What was typed, with a formula converted from the spelling a formula bar shows when `display`
/// says it is in that spelling.
fn typed(input: &str, display: bool) -> Result<String, String> {
    if display && input.starts_with('=') {
        grind_sheet::formula::display::from_display(input).map_err(|e| format!("{input}: {e}"))
    } else {
        Ok(input.to_owned())
    }
}

/// What the flags of `sheet validate` have cells accept, `None` without one.
fn accepted(app: &App, said: &ValidateAccepts) -> Result<Option<Accepts>, String> {
    let formula = |text: &str| -> Result<String, String> {
        let text = text.trim().trim_prefix('=');
        app.check_formula(&format!("={text}")).say()?;
        Ok(text.to_owned())
    };
    if !said.list.is_empty() {
        return Ok(Some(Accepts::OneOf(said.list.clone())));
    }
    if let Some(cells) = &said.from {
        return validation::list_from(app, cells).say().map(Some);
    }
    if let Some(condition) = &said.formula {
        return Ok(Some(Accepts::While(formula(condition)?)));
    }
    let measured = [
        (&said.whole, Measure::Whole),
        (&said.decimal, Measure::Decimal),
        (&said.date, Measure::Date),
        (&said.time, Measure::Time),
        (&said.length, Measure::Length),
    ];
    for (test, measure) in measured {
        if let Some(test) = test {
            let test = Test::typed(test, app.null_date(), app.locale().as_ref(), formula)?;
            return Ok(Some(Accepts::Measured(measure, test)));
        }
    }
    Ok(said.anything.then_some(Accepts::Anything))
}

/// Name, on standard error, each function a formula calls that this build does not have: the
/// formula is stored or evaluated all the same, and reads #NAME?.
fn unknown_functions(input: &str) {
    if !input.starts_with('=') {
        return;
    }
    let implemented = grind_sheet::formula::funcs::implemented();
    for name in grind_sheet::formula::funcs::used(input).unwrap_or_default() {
        if !implemented.contains(&name.as_str()) {
            eprintln!(
                "grind: {}",
                tr!(
                    "{name} is not a function grind has, so this reads #NAME?; `grind sheet functions` lists the ones it has",
                    name = name
                )
            );
        }
    }
}

fn traced(
    app: &App,
    sheet: usize,
    pos: Pos,
    formula: &str,
    overlay: &grind_sheet::formula::trace::Overlay,
) -> Result<Vec<String>, String> {
    use grind_sheet::formula::display;
    // The CLI takes a formula as the file stores it; a trace's spans are in display syntax.
    let shown = display::to_display(formula).map_err(|e| e.to_string())?;
    let trace = app.trace(sheet, pos, &shown, overlay).say()?;
    let sheets: Vec<String> = (0..).map_while(|i| app.sheet_name(i).ok()).collect();
    let rows: Vec<(String, String)> = trace
        .rows()
        .into_iter()
        .map(|(depth, node)| {
            let indent = "  ".repeat(depth);
            // An omitted parameter (§5.6) has no text to show and nothing to come to.
            if node.range.is_empty() {
                (format!("{indent}(omitted)"), String::new())
            } else {
                (
                    format!("{indent}{}", &shown[node.range.clone()]),
                    node.came_to.spelled(&sheets, sheet),
                )
            }
        })
        .collect();
    let width = rows
        .iter()
        .map(|(left, _)| left.chars().count())
        .max()
        .unwrap_or(0);
    Ok(rows
        .into_iter()
        .map(|(left, answer)| {
            let pad = width - left.chars().count();
            if answer.is_empty() {
                left
            } else {
                format!("{left}{}  {answer}", " ".repeat(pad))
            }
        })
        .collect())
}

/// A locale tag as a person types one — `de-DE`, or a bare `de`.
pub(super) fn locale(value: &str) -> Result<grind_sheet::locale::Locale, String> {
    grind_sheet::locale::Locale::parse(value)
        .ok_or_else(|| tr!("{value}: expected a language tag like de-DE", value = value))
}

/// Undo history lives in the session file, never in the document.
fn require_session(cli: &Cli, what: &str) -> Result<(), String> {
    if cli.session.is_none() {
        return Err(tr!(
            "{what} needs --session: history is not stored in the document",
            what = what
        ));
    }
    Ok(())
}

/// A rectangle of cells, read the only way a shell may read them.
///
/// `shown` decides the text column *and* whether the read asks for `doc/view-modes.md`'s
/// overlays: deriving a role needs a document-wide analysis, so a plain `view` does not pay
/// for one and a `--roles` view does.
#[expect(
    clippy::too_many_arguments,
    reason = "one caller, which has each of these as a flag of its own"
)]
fn cells(
    app: &App,
    file: &Path,
    sheet: usize,
    start: Pos,
    end: Pos,
    max_rows: u32,
    shown: Shown,
    overlays: Overlays,
) -> Result<CellsReport, String> {
    let last_row = end
        .row
        .min(start.row.saturating_add(max_rows.saturating_sub(1)));
    let rows = start.row..last_row.saturating_add(1);
    let cols = start.col..end.col.saturating_add(1);
    let name = app.sheet_name(sheet).say()?;
    let viewport = app
        .get_viewport_with(sheet, rows.clone(), cols.clone(), overlays)
        .say()?;

    let mut out = Vec::new();
    for row in rows.clone() {
        for col in cols.clone() {
            let pos = Pos::new(row, col);
            let value = viewport.get(row, col).cloned().unwrap_or(CellValue::Empty);
            out.push(Cell {
                address: a1::format(None, pos),
                value: report::show(&value),
                text: viewport.text(row, col).unwrap_or_default().to_owned(),
                kind: report::kind(&value),
                formula: app.formula(sheet, pos).say()?,
                named_formula: if overlays.names {
                    app.named_formula(sheet, pos).say()?
                } else {
                    None
                },
                role: viewport
                    .role(row, col)
                    .map(grind_sheet::view::CellRole::name),
                name: viewport.name_at(row, col).map(str::to_owned),
                findings: viewport
                    .findings(row, col)
                    .iter()
                    .map(|f| report::Finding {
                        rule: f.rule,
                        severity: f.severity,
                        message: f.message.clone(),
                    })
                    .collect(),
            });
        }
    }
    Ok(CellsReport {
        path: show_path(file),
        sheet: name,
        shown,
        cells: out,
        rows: rows.end - rows.start,
        cols: cols.end - cols.start,
    })
}

/// One line for each thing `what` finds in what a sheet prints.
fn printed(app: &App, what: impl Fn(&grind_sheet::Print) -> Vec<String>) -> Report {
    lines((0..app.sheet_count()).flat_map(|sheet| {
        let name = app.sheet_name(sheet).unwrap_or_default();
        let found = app.printing(sheet).map_or_default(|p| what(&p.print));
        found.into_iter().map(move |one| (name.clone(), one))
    }))
}

/// A run of columns (`B`, `B:D`, `Data.B:D`) or of rows (`3`, `3:7`) as the sheet and the
/// corners `core::a1` resolves it to.
///
/// A single track is spelled as a range of one and goes down the same path, so this stays
/// two lines and does no index arithmetic — §5.8's whole-column and whole-row forms are
/// already what a lone `B` or `3` means, and the only `+ 1` in the workspace stays in `a1`.
fn tracks(app: &App, spec: &str) -> Result<(usize, Pos, Pos), String> {
    let spec = if spec.contains(':') {
        spec.to_owned()
    } else {
        format!("{spec}:{spec}")
    };
    a1::resolve(app, &a1::parse(&spec).say()?).say()
}

/// [`tracks`], plus which axis the spec named — a whole-column reference (`B`, `B:D`) has
/// no row of its own to be a whole one, and a whole-row reference is the same the other way
/// round, which is what `hide` needs to know and `width`/`height` do not, since each of
/// those already commits to one axis by its own name.
fn hide_tracks(app: &App, spec: &str) -> Result<(usize, std::ops::Range<u32>, bool), String> {
    let full = if spec.contains(':') {
        spec.to_owned()
    } else {
        format!("{spec}:{spec}")
    };
    let reference = a1::parse(&full).say()?;
    let is_cols = reference.start.col.is_some() && reference.start.row.is_none();
    let (sheet, start, end) = a1::resolve(app, &reference).say()?;
    let range = if is_cols {
        start.col..end.col + 1
    } else {
        start.row..end.row + 1
    };
    Ok((sheet, range, is_cols))
}

/// What a rule draws, as the `sheet rule` flags that would draw it.
fn rule_look(style: &CellStyle) -> String {
    let mut out = Vec::new();
    if let Some(w) = &style.font_weight {
        out.push(if w == "bold" {
            "--bold".to_owned()
        } else {
            format!("weight={w}")
        });
    }
    if let Some(s) = &style.font_style {
        out.push(if s == "italic" {
            "--italic".to_owned()
        } else {
            format!("slant={s}")
        });
    }
    if style.is_underlined() {
        out.push("--underline".to_owned());
    }
    if style.is_struck() {
        out.push("--strike".to_owned());
    }
    for (flag, value) in [
        ("--size", &style.font_size),
        ("--color", &style.color),
        ("--background", &style.background),
    ] {
        if let Some(value) = value {
            out.push(format!("{flag} {value}"));
        }
    }
    if let Some(border) = style.uniform_border() {
        out.push(format!("--border {border:?}"));
    }
    out.join(" ")
}

fn single(app: &App, address: &str) -> Result<(usize, Pos, Pos), String> {
    let reference = a1::parse(address).say()?;
    if !a1::is_single(&reference) {
        return Err(tr!(
            "{address}: expected one cell, not a range",
            address = address
        ));
    }
    a1::resolve(app, &reference).say()
}

/// A comment as one line: its text with its line breaks spelled, then who, when and whether it
/// stays shown, each when it says so.
fn comment_line(comment: &grind_sheet::Comment) -> String {
    let text = comment.text.replace('\\', "\\\\").replace('\n', "\\n");
    let text = text.replace('\t', "\\t");
    let shown = comment.shown.then(|| "shown".to_owned());
    let author = comment.author.as_ref().map(|who| format!("by {who}"));
    let date = comment.date.as_ref().map(|when| format!("on {when}"));
    let said = [Some(text), author, date, shown];
    said.into_iter().flatten().collect::<Vec<_>>().join("\t")
}

fn dependencies(
    app: &App,
    sheet: usize,
    pos: Pos,
    found: &grind_sheet::graph::Dependencies,
) -> Result<report::DependenciesReport, String> {
    use grind_sheet::graph::Entry;
    let place = |sheet: usize, pos: Pos| -> Result<String, String> {
        Ok(a1::format(Some(&app.sheet_name(sheet).say()?), pos))
    };
    fn entries(app: &App, level: &[Entry]) -> Result<Vec<report::DependencyReport>, String> {
        level
            .iter()
            .map(|entry| {
                let area = &entry.area;
                let address = a1::area(app, area).say()?;
                let value = match area.single() {
                    Some(cell) => app
                        .get_viewport(cell.sheet, area.rows.clone(), area.cols.clone())
                        .say()?
                        .text(cell.pos.row, cell.pos.col)
                        .map(str::to_owned),
                    None => None,
                };
                Ok(report::DependencyReport {
                    address,
                    value,
                    cycle: entry.closes_cycle,
                    next: entries(app, &entry.next)?,
                    broken: entry.broken.clone(),
                })
            })
            .collect()
    }
    // Numbered as `rule` lists rules, from 1, and as `chart-list` lists charts, from 0.
    let readers = |found: &[grind_sheet::graph::Reader], first: usize| -> Result<Vec<_>, String> {
        found
            .iter()
            .map(|reader| {
                Ok(report::ReaderReport {
                    sheet: app.sheet_name(reader.sheet).say()?,
                    number: reader.number + first,
                })
            })
            .collect()
    };
    let incomplete = found
        .incomplete
        .iter()
        .map(|reason| reason.says(app).say())
        .collect::<Result<_, String>>()?;
    Ok(report::DependenciesReport {
        cell: place(sheet, pos)?,
        reads: entries(app, &found.reads)?,
        broken: found.broken.clone(),
        read_by: entries(app, &found.read_by)?,
        rules: readers(&found.rules, 1)?,
        validations: readers(&found.validations, 1)?,
        charts: readers(&found.charts, 0)?,
        incomplete,
    })
}

fn shown(
    app: &App,
    file: &Path,
    address: &str,
    style: bool,
    format: bool,
) -> Result<Report, Failure> {
    let (sheet, pos, _) = single(app, address)?;
    Ok(Report::CellStyle(Box::new(report::CellStyleReport {
        path: file.display().to_string(),
        sheet: app.sheet_name(sheet).say()?,
        address: a1::format(None, pos),
        style: if style {
            app.style_at(sheet, pos).say()?
        } else {
            None
        },
        format: if format {
            app.format_at(sheet, pos).say()?
        } else {
            None
        },
    })))
}

/// `--text`, as the core's typing rule spells it. The rule lives in `App::enter`, so a
/// document edited from a shell and one edited from the CLI cannot disagree about what
/// `123` in a cell means.
fn forced_text(value: &str, force: bool) -> String {
    if force {
        format!("'{value}")
    } else {
        value.to_owned()
    }
}

fn mode(recalc: bool) -> RecalcMode {
    if recalc {
        RecalcMode::Document
    } else {
        RecalcMode::No
    }
}

/// A delimiter as a person names one.
///
/// The four that have names have them, because a shell is a poor place to type a tab and a
/// literal `;` needs quoting in most of them. Anything else is the character itself — one
/// character, so a typo becomes a message rather than a silently unmatched separator.
pub(super) fn delimiter(value: &str) -> Result<char, String> {
    let named = match value {
        "comma" => Some(','),
        "semicolon" => Some(';'),
        "tab" | "\\t" => Some('\t'),
        "pipe" => Some('|'),
        "space" => Some(' '),
        _ => None,
    };
    let mut chars = value.chars();
    let delimiter = match (named, chars.next(), chars.next()) {
        (Some(named), ..) => named,
        (None, Some(one), None) => one,
        _ => {
            return Err(tr!(
                "{value}: expected one character, or one of comma, semicolon, tab, pipe, space",
                value = value
            ));
        }
    };
    match delimiter {
        // A quote is how a field escapes the delimiter; the two cannot be the same character
        // and still describe a readable file.
        '"' | '\'' | '\n' | '\r' => Err(tr!(
            "{value}: not usable as a field separator",
            value = value
        )),
        _ => Ok(delimiter),
    }
}

/// An inspection as the lines `grind sheet inspect` prints, in a person's words.
fn inspection(app: &App, seen: &grind_sheet::inspect::Inspection) -> Vec<(String, String)> {
    use grind_sheet::inspect::{Fact, State, Subject, Verb};
    let subject = match seen.subject {
        Subject::Cell => "cell",
        Subject::Range => "range",
        Subject::Columns => "columns",
        Subject::Rows => "rows",
        Subject::Sheet => "sheet",
        Subject::Chart(_) => "chart",
    };
    let mut out = vec![("subject".to_owned(), subject.to_owned())];
    let number = |n: f64| app.display_number(n);
    for fact in &seen.facts {
        match fact {
            Fact::Size { cols, rows } => out.push(("size".into(), format!("{cols} × {rows}"))),
            Fact::Filled(n) => out.push(("filled".into(), number(*n))),
            Fact::Totals { sum, average } => {
                out.push(("sum".into(), number(*sum)));
                out.push(("average".into(), number(*average)));
            }
            Fact::Formulas(n) => out.push(("formulas".into(), n.to_string())),
            Fact::Merged => out.push(("merged".into(), "yes".into())),
            Fact::ChartKind(kind) => out.push(("kind".into(), chart_kind(*kind).into())),
        }
    }
    for (toggle, state) in &seen.properties {
        let state = match state {
            State::On => "on",
            State::Off => "off",
            State::Mixed => "mixed",
        };
        let name = format!("{toggle:?}")
            .to_lowercase()
            .replace("align", "align-");
        out.push((name, state.to_owned()));
    }
    let verbs: Vec<String> = seen
        .verbs
        .iter()
        .map(|verb| match verb {
            Verb::ChartKind(kind) => format!("change-to-{}", chart_kind(*kind)),
            other => kebab(&format!("{other:?}")),
        })
        .collect();
    out.push(("verbs".into(), verbs.join(" ")));
    out
}

fn chart_kind(kind: grind_sheet::ChartKind) -> &'static str {
    match kind {
        grind_sheet::ChartKind::Bar => "bar",
        grind_sheet::ChartKind::Line => "line",
        grind_sheet::ChartKind::Pie => "pie",
        grind_sheet::ChartKind::Area => "area",
    }
}
