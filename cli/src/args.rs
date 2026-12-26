// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line as clap parses it: every subcommand, its arguments and their values. Every
//! `///` here is `--help` text, written for the person running the command.
#![expect(
    clippy::doc_markdown,
    reason = "these doc comments are printed by --help, where a backtick is a character"
)]
#![expect(
    clippy::struct_field_names,
    reason = "a field is named as its flag is spelled, whatever its verb is called"
)]

use super::{App, Format, Parser, PathBuf, Say, Subcommand, ValueEnum, a1, init};
use std::fmt::Write as _;

pub(crate) mod sheet;
pub(crate) mod text;

use sheet::Command;
use text::TextCommand;

fn long_version() -> &'static str {
    use std::sync::OnceLock;
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| grind_sheet::build_info::describe_version(env!("CARGO_PKG_VERSION")))
}

/// The formula language, for every command that takes a formula: the one thing a script cannot
/// guess, since it is not the syntax a spreadsheet's formula bar shows.
const FORMULA_SYNTAX: &str = "\
Formula syntax:
  A formula is OpenFormula, the formula language of the ODF standard: what an .ods file
  stores and LibreOffice writes. It is not Excel's syntax, nor what a formula bar shows.
  grind takes it and prints it verbatim, so four rules matter:

  1. Every reference is in brackets, and every cell address in it starts with a dot.
       [.A1]              A1 on the formula's own sheet
       [Data.A1]          A1 on the sheet Data
       ['Q1 Sales'.A1]    a sheet name with spaces or punctuation, in single quotes
       [.A1:.B9]          a range: the second end has its own dot
       [Data.A1:.B9]      a range on another sheet; the second end inherits the sheet
       [.$A$1]            absolute column and row, which fill leaves alone
       [.A:.A]  [.2:.5]   whole columns, whole rows
     Column letters are capitals. A bare A1 is not a reference, and is refused — unless
     --display says the formula is spelled as a formula bar shows it, =SUM(B2:B4), which
     set, paste and eval then convert.
  2. Arguments are separated by ; never by ,     =ROUND([.A1];2)
  3. A decimal point is a dot, in every locale:  =[.A1]*1.5
  4. A function Excel has and ODF does not is written with COM.MICROSOFT. in front:
       =COM.MICROSOFT.MAXIFS([.C2:.C9];[.A2:.A9];\"east\")

  Text is in double quotes, a quote inside it doubled: =\"say \"\"hi\"\"\". TRUE() and FALSE()
  are written as calls. A criterion (COUNTIF, SUMIFS, ...) is text such as \">=10\", \"<>\" or
  \"east*\", where * and ? are wildcards. Operators: + - * / ^ & % = <> < <= > >=.

  A formula that does not parse, or one with a bare cell address, is refused with what to
  write instead, and nothing is stored. A function grind does not have is stored and reads
  #NAME?; `grind sheet functions` lists the ones it has.

Examples:
  grind sheet set book.ods C2 '=[.A2]*[.B2]'
  grind sheet set book.ods Summary.B1 '=SUM([Data.B2:.B100])'
  grind sheet set book.ods D1 '=SUMIFS([.C2:.C9];[.A2:.A9];\"east\";[.B2:.B9];\">100\")'
  grind sheet eval book.ods A1 '=AVERAGE([Data.B2:.B100])'   evaluate without storing
  grind sheet set book.ods C2 --display '=A2*B2'              stores =[.A2]*[.B2]
  grind sheet fmt --from-display '=SUM(B2:B4)'                prints =SUM([.B2:.B4])
  grind sheet functions --long --filter IFS                   how to call each function

  In a shell, put a formula in single quotes: $ [ ] ; and \" mean something there.";

/// How a script is written, for `build` and `test`: enough to write a first one, and where the
/// rest of the vocabulary is.
const SCRIPT_PRIMER: &str = "\
Writing a script:
  A script is Rhai, and its last expression is the document it built. A spreadsheet:

    let s = sheet(\"Sales\");
    s.push(row([\"Region\", \"Q1\", \"Q2\"]).bold());
    s.push([\"North\", 4200, 4800]);
    s.push([\"South\", 3100, 3300]);
    s.push(row([\"Total\", sum_above(), sum_above()]).bold());
    s

  A text document:

    let d = text();
    d.heading(1, \"Quarterly report\");
    d.para(\"Revenue rose **12%** on the year.\");
    d

  In a row, a number is a number, a string is text, and a string starting with = is a
  formula in OpenFormula syntax (`grind sheet set --help` has it), checked as `set` checks
  one: \"=[.B2]*2\". formula(\"B2*2\") takes the spelling a formula bar shows instead, and
  () leaves a cell empty. A mistake fails the build with the script's line and column.

  `grind definitions` prints every function a script can call, with its parameters and what
  it does; calling one that does not exist names the nearest. `grind init` writes a starter
  script with its tests, and `grind test` runs a script's test_ functions.";

#[derive(Parser)]
#[command(
    name = "grind",
    version,
    long_version = long_version(),
    about = "Drive the ODF suite from the shell",
    long_about = "Drive the ODF suite from the shell. New to it, or a program driving it? `grind \
        guide` is one page on how the commands fit together.\n\n\
        Commands are grouped by the kind of document they act on — `grind sheet …` for \
        spreadsheets — with a few verbs at the top level that work on any ODF document and \
        decide what it is by reading it.\n\n\
        Each invocation loads the file, applies one command and writes it back. Pass \
        --session to carry undo history across invocations; without it every command starts \
        with empty history.\n\n\
        Numbers in a new document, format or CSV import follow --locale, else the setting \
        locale (`grind settings`), else the system's (LANG). A script that must write the same file \
        on every machine sets GRIND_LOCALE first: en-US, de-DE, or none.",
    after_long_help = "\
Exit status:
  0  done
  1  refused: the input was read and the command cannot do what it asks — a formula that
     does not parse, a sheet that does not exist; also a script that stopped with an error
  2  the command line itself: an unknown command or flag, a missing argument
  3  a file named on the command line cannot be read, or is not a document the command opens
  4  a check ran and failed: lint found an error, a test failed, a --strict import would lose
     something
  diff --exit-code exits 1 when the documents differ, as git diff does, and merge when both
  versions changed the same thing.

  With --format json, a failure is one JSON object on standard error:
    {\"error\":{\"kind\":\"refused\",\"message\":\"…\"},\"exit\":1}
  kind is refused, script, usage or unreadable; a script's failure adds
  \"at\":{\"file\":…,\"line\":…,\"column\":…}."
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Top,

    /// File holding undo history between invocations
    #[arg(long, global = true, value_name = "PATH")]
    pub(crate) session: Option<PathBuf>,

    /// Output format
    #[arg(long, global = true, value_enum, default_value = "text")]
    pub(crate) format: Format,

    /// Apply the command and report the result, but write nothing to disk
    #[arg(long, global = true)]
    pub(crate) dry_run: bool,

    /// Write no name, no time and no printer into what this command saves or exports, and take
    /// out any the file already carries — as the setting identity.anonymous does for every command
    #[arg(long, global = true)]
    pub(crate) anonymous: bool,
}

/// The first level: an application, or a verb that needs none — one that reads the document's kind
/// from the file, or `build`, which has no document to read.
/// Where new rows or columns of a table go.
#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Side {
    Above,
    Below,
    Left,
    Right,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Lines {
    Rows,
    Columns,
}

/// Whose version `merge` takes where both changed the same thing.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub(crate) enum PreferArg {
    Mine,
    Theirs,
}

impl From<PreferArg> for grind_core::Side {
    fn from(prefer: PreferArg) -> Self {
        match prefer {
            PreferArg::Mine => grind_core::Side::Mine,
            PreferArg::Theirs => grind_core::Side::Theirs,
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum Top {
    /// Spreadsheets — cells, formulas, sheets, number formats
    ///
    /// A cell is addressed as A1, a cell on another sheet as Data.A1, a range as B2:D40 or
    /// Data.B2:D40, whole columns as C:C. Those addresses are arguments; inside a formula,
    /// references are written in OpenFormula's brackets instead, as below.
    ///
    /// Every command reads the file and writes it back. To fill many cells, `paste` takes
    /// tab-separated rows in one call; `view` and `get` read, with --format json for a script.
    #[command(after_long_help = FORMULA_SYNTAX)]
    Sheet {
        #[command(subcommand)]
        command: Command,
    },

    /// Text documents — paragraphs, headings, lists, outlines
    ///
    /// Blocks are addressed by position (p12), by an offset within one (p12+40), by a range
    /// (p12:p20), by a bookmark (#intro) or by outline path (§2.1.3, or s2.1.3). Bookmarks and
    /// outline paths keep pointing at the same place after edits elsewhere in the document; p12
    /// does not. A place in a footnote or endnote is its mark's place, a slash and the place in
    /// the note: p12+40/p1+3 is the third character of the first paragraph of the note marked at
    /// p12+40, which get, set, type, erase, split and format take.
    Text {
        #[command(subcommand)]
        command: TextCommand,
    },

    /// What a document is, and what is in it
    ///
    /// Works on any ODF document; the kind is read from the file, not guessed from its name.
    Info { file: PathBuf },

    /// Print or set a document's title, subject, description, keywords and author
    ///
    /// With no option, prints what the document says about itself: these and who made it, when,
    /// and with what. Each option sets one field and leaves the others as they are; an empty
    /// value removes the field. Works on any ODF document, and a PDF exported from it carries the
    /// same fields. Nothing else in the file changes.
    Meta {
        file: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        subject: Option<String>,
        #[arg(long)]
        description: Option<String>,
        /// One keyword; repeatable. Replaces the keywords the document had
        #[arg(long = "keyword", value_name = "KEYWORD")]
        keywords: Vec<String>,
        /// Remove every keyword
        #[arg(long, conflicts_with = "keywords")]
        no_keywords: bool,
        /// Who wrote it. Given no name, yours: the setting identity.name, else your
        /// account's full name
        #[arg(long, num_args = 0..=1, default_missing_value = "", value_name = "NAME")]
        author: Option<String>,
        /// Remove the author, and who saved it last
        #[arg(long, conflicts_with = "author")]
        no_author: bool,
    },

    /// Check a document for problems, whatever kind it is
    ///
    /// Runs the spreadsheet or the text document checks, depending on the file. Exits with
    /// status 4 when it finds an error.
    Lint {
        file: PathBuf,
        /// Report the house-style hints too, which are off by default
        #[arg(long)]
        hints: bool,
        /// Silence one rule, by id; repeatable
        #[arg(long, value_name = "RULE")]
        off: Vec<String>,
    },

    /// Find some text in every document of a directory
    ///
    /// Looks in every .ods, .fods, .odt and .fodt in DIR and the directories below it, whatever the
    /// case of the letters. One line per place: the document, the address in it and what is there,
    /// tab-separated. In a spreadsheet it looks at what was typed, so a formula rather than its
    /// result. Directories whose name starts with a dot are left out, and links are not followed.
    Search {
        /// The directory of documents
        dir: PathBuf,
        /// What to look for
        #[arg(allow_hyphen_values = true)]
        query: String,
    },

    /// Print any document as its projection, whatever kind it is
    ///
    /// The projection is the document as plain text — what a `.grind` file holds. Useful for `git
    /// diff`: with `*.ods diff=grind` in `.gitattributes` and `git config diff.grind.textconv
    /// "grind project"`, a diff of a changed document shows the cells and blocks that changed.
    Project {
        file: PathBuf,
        /// Print what each stretch of the text is instead: one `kind<TAB>start<TAB>end` line per
        /// token
        #[arg(long, conflicts_with = "anchors")]
        tokens: bool,
        /// Print where each cell or block is instead: one `address<TAB>line<TAB>start<TAB>end`
        /// line per address
        #[arg(long)]
        anchors: bool,
        /// With --anchors, for a .grind file: positions in the file as written
        ///
        /// A .grind somebody wrote has its own comments and alignment, so its lines are not the
        /// ones `project` prints. This gives each address's place in the file itself.
        #[arg(long, requires = "anchors")]
        as_read: bool,
    },

    /// Show what changed between two versions of a document
    ///
    /// Compares what the documents say rather than how their files spell it. For a spreadsheet:
    /// the cells whose formula or value was edited, apart from the cells that only compute
    /// something else as a result, sheets added, removed or renamed, restyled cells and names. For
    /// a text document: blocks added (+), removed (-), changed (~, word by word, with [-removed-]
    /// and {+added+} words), moved (>) and reformatted (*). A removed block is numbered as it was
    /// in the earlier version, every other one as it is in the later. Both files must be the same
    /// kind.
    ///
    /// To have git use it, add `*.ods diff=grind` — and the same for .fods, .odt and .fodt — to
    /// `.gitattributes`, and run:
    ///
    ///   git config diff.grind.command "grind diff --git"
    Diff {
        /// The earlier version and the later one; with --git, the seven arguments git passes
        #[arg(required = true, num_args = 2..)]
        files: Vec<PathBuf>,
        /// Take the arguments git passes to a diff command: path, then the old file, its hash and
        /// mode, then the new file, its hash and mode
        #[arg(long)]
        git: bool,
        /// Exit with status 1 when the documents differ, as `diff` does
        #[arg(long)]
        exit_code: bool,
    },

    /// Merge two versions of a document that were made from the same one
    ///
    /// Brings what MINE changed since BASE into THEIRS and writes the result to OUT, which may be
    /// one of the three. In a spreadsheet the versions are merged cell by cell, in a text document
    /// paragraph by paragraph. Something only one of them changed is taken from it. What both changed,
    /// each its own way, is a clash: it is listed with both versions, nothing is written and the
    /// exit status is 1, unless --prefer settles it.
    ///
    /// A sheet's rows, columns or sheets inserted, removed or moved in either version make the whole
    /// document one clash, and so does something in MINE this program does not understand and could
    /// not carry over, such as a comment. A merged spreadsheet is recalculated.
    ///
    /// To have git merge documents this way, add `*.ods merge=grind` — and the same for .fods, .odt
    /// and .fodt — to `.gitattributes`, and run:
    ///
    ///   git config merge.grind.driver "grind merge %O %A %B -o %A"
    ///
    /// After a clash git leaves your version in place and the file marked as in conflict: settle it
    /// with --prefer, or by hand, and `git add` it.
    Merge {
        /// The version both were made from
        base: PathBuf,
        /// One version
        mine: PathBuf,
        /// The other, whose file the result is saved over: what this program does not understand in
        /// it stays
        theirs: PathBuf,
        /// Where to write the result; its extension picks the form, as for `convert`
        #[arg(short, long)]
        out: PathBuf,
        /// Settle every clash this way
        #[arg(long, value_enum)]
        prefer: Option<PreferArg>,
    },

    /// Build a document from a script
    ///
    /// Runs a Rhai script that returns a document, and writes it. The output's extension picks the
    /// file format, as for `convert`; whether it is a spreadsheet or a text document comes from
    /// the script.
    ///
    /// A script cannot touch the filesystem (beyond reading JSON data, see --data), the network,
    /// the clock or randomness, so the same script builds the same file on every machine. One that
    /// runs too long stops with an error and a line number.
    #[command(after_long_help = SCRIPT_PRIMER)]
    Build {
        /// The script to run
        script: PathBuf,
        /// Where to write the document: .ods/.fods, .odt/.fodt or .grind. A script that returns a
        /// map of names to documents (one letter per recipient, say) writes a series, and this is
        /// then a directory holding `<name>.<ext>` for each — `fodt` or `fods` unless --as says
        /// otherwise
        #[arg(short, long, value_name = "PATH")]
        out: PathBuf,
        /// What to write a series as: fodt, odt, fods, ods, grind — or pdf for text documents, set
        /// in the bundled fonts only so the PDFs come out the same on any machine
        #[arg(long = "as", value_name = "EXT")]
        series_as: Option<String>,
        /// Directory the script may read data from, instead of its own
        ///
        /// A script reads JSON files from inside this directory only: `..`, absolute paths and
        /// symlinks pointing out are refused. By default it is the script's own directory, so
        /// `json("prices.json")` reads the file beside it.
        #[arg(long, value_name = "DIR")]
        data: Option<PathBuf>,
        /// Skip the recalculation at the end
        ///
        /// Each formula is calculated where it is written, so this matters only for a formula that
        /// reads a cell the script fills later: it keeps the value it had then and is reported as
        /// stale.
        #[arg(long)]
        no_recalc: bool,
    },

    /// Run the tests in a script
    ///
    /// Builds the document exactly as `grind build` does, recalculates it, and calls every
    /// function in the script whose name starts with `test_` with the document it built —
    /// `fn test_total(d) { assert_eq(d.cell("B6").value, 15400); }`. Each failure is reported
    /// with the line of the assertion that failed. The command exits with status 4 if any test
    /// failed, and fails if the script defines none. Nothing is written.
    #[command(after_long_help = SCRIPT_PRIMER)]
    Test {
        /// The script to test
        script: PathBuf,
        /// Directory the script may read data from, instead of its own — as for `build`
        #[arg(long, value_name = "DIR")]
        data: Option<PathBuf>,
    },

    /// How the commands fit together, on one page — start here
    ///
    /// For a person or a program driving grind from a script: a spreadsheet and a text document
    /// from start to finish, the address and formula rules, writing many cells at once, undo,
    /// and what an error looks like.
    Guide,

    /// Write the user guide to a file
    ///
    /// The guide every window's Help menu opens, as the flat text document it is. Read it with
    /// `grind text view`, or turn it into a PDF with `grind text export-pdf`.
    UserGuide {
        /// Where to write it, as a .fodt
        out: PathBuf,
    },

    /// Print what an editor needs to help you write a script or a projection
    ///
    /// Every function a script can call, with its parameters, types and documentation, as a Rhai
    /// definition file. Save it beside your scripts and an editor that understands Rhai offers
    /// completion and hover:
    ///
    ///   grind definitions > grind.d.rhai
    ///
    /// Rhai's own standard library is left out; editors already know it.
    Definitions {
        /// Print VS Code snippets instead of a Rhai definition file
        ///
        /// The same functions, as snippets VS Code offers without a language server:
        ///
        ///   grind definitions --snippets > .vscode/grind.code-snippets
        #[arg(long)]
        snippets: bool,
        /// Print VS Code snippets for writing a .grind file instead
        ///
        /// Every node of the spreadsheet and text projections, with its arguments as tab stops:
        ///
        ///   grind definitions --projection > .vscode/grind-projection.code-snippets
        ///
        /// Always snippets, so --snippets beside it changes nothing.
        #[arg(long)]
        projection: bool,
    },

    /// Run the language server, for an editor, over stdin and stdout
    ///
    /// For .grind files: problems on the right line, hover over a cell for its formula and what it
    /// shows, the value each formula computes shown beside it (never written into the file), go to
    /// a name's definition, and completion of nodes, functions and names. For .rhai scripts:
    /// completion and hover for every function, and syntax errors as you type; the script is
    /// checked, never run. Point your editor's language client at `grind lsp`.
    Lsp,

    /// Serve a directory of documents to the browser version of grind, on this computer only
    ///
    /// Serves the browser version at http://127.0.0.1:8080/ (or --port). It lists the documents
    /// in DIR, opens them, and saves them back in place. Any .ods, .fods, .odt or .fodt below DIR
    /// is listed; any other program editing those files sees the same documents. When DIR is in a
    /// git repository, every save is a commit, and the page shows a document's history and can
    /// restore an earlier version. It listens on 127.0.0.1 only: no other computer can reach it
    /// unless you put a reverse proxy in front of it yourself, and then --host names it.
    Serve {
        /// The directory of documents
        dir: PathBuf,
        /// The port on 127.0.0.1; 0 picks a free one
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// A directory holding the built browser version; without it, the one installed with grind
        #[arg(long, value_name = "DIR")]
        page: Option<PathBuf>,
        /// Another name requests may be addressed to: your reverse proxy's
        #[arg(long = "host", value_name = "NAME")]
        hosts: Vec<String>,
        /// Keep every version: make DIR a git repository if it is not in one already. Needs git
        #[arg(long)]
        history: bool,
        /// The request header your reverse proxy puts the user in, who is then the author of the
        /// versions they save. A write without it is refused. Only with a proxy that replaces
        /// whatever the browser sent under that name: grind believes it
        #[arg(long, value_name = "NAME")]
        user_header: Option<String>,
    },

    /// A scratch calculator whose lines can become a spreadsheet
    ///
    /// Each line is a formula without its leading =, as `1200 * 1.19`. `#3` reads line 3, and
    /// `vat = 0.19` names a line so others can write `vat`. To compare instead of naming, start
    /// the line with =, as in `=vat=0.19`. Numbers are written the way --locale writes them.
    ///
    /// With one line, prints its value; with several, one row per line. With no lines, reads them
    /// from standard input, or, at a terminal, starts an interactive tape (`:help` there lists its
    /// commands). --save writes the tape as a spreadsheet: one row per line, its name or #n in
    /// column A and its number or formula in column B, every name a named range. --open reads
    /// such a spreadsheet back as the tape to start from; any other is refused, with the reason.
    Calc {
        /// The lines, in order
        lines: Vec<String>,
        /// How numbers are written, e.g. de-DE for 1.234,5. Defaults to the
        /// setting locale, then the system's (LANG)
        #[arg(long, value_parser = crate::sheet::locale)]
        locale: Option<grind_sheet::locale::Locale>,
        /// Start from a tape saved with --save; the lines given are added after it, and its
        /// numbers are written the way the spreadsheet's own locale writes them
        #[arg(long, value_name = "FILE", conflicts_with = "locale")]
        open: Option<PathBuf>,
        /// Write the tape as a spreadsheet: .ods for a package, .grind for its projection, any
        /// other name one flat XML file
        #[arg(long, value_name = "FILE")]
        save: Option<PathBuf>,
        /// Overwrite --save's file if it already exists
        #[arg(long, requires = "save")]
        force: bool,
        /// Move a number out of a line into a named line before it: `--extract '#3' 0.19 vat`.
        /// Prints the tape afterwards
        #[arg(long, num_args = 3, value_names = ["LINE", "NUMBER", "NAME"])]
        extract: Option<Vec<String>>,
        /// With --extract, which occurrence of the number when the line has it more than once,
        /// counting from 1
        #[arg(long, requires = "extract")]
        nth: Option<usize>,
    },

    /// Set up a directory for writing scripts and projections in an editor
    ///
    /// Writes a starter — by default a script that builds a spreadsheet (model.rhai, with its
    /// data.json and its tests); --template picks a hand-written spreadsheet or text document
    /// instead — and around it what an editor and git need: VS Code's recommended extensions,
    /// settings and tasks, the vocabulary as snippets and a Rhai definition file, and an
    /// .editorconfig, .gitignore and .gitattributes. In a git repository's root it also points
    /// `diff=grind` at `grind project`, so `git diff` reads an .ods as the cells that changed.
    ///
    /// Nothing that exists is overwritten: a file with other content is kept and the report
    /// says what it is missing, and --force replaces it. Running it twice writes nothing the
    /// second time. No editor is touched — extensions are recommended, never installed — and
    /// nothing written here is read back by grind, so any of it can be deleted.
    ///
    /// The vocabulary files it writes are this grind's, so a newer grind finds them `stale`;
    /// `grind init --update` rewrites those and touches nothing else.
    Init {
        /// The directory to set up, created if missing
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// The starter to write: `generator` by default in a new directory, none in one set up
        /// before
        #[arg(long, value_enum)]
        template: Option<init::Template>,
        /// Rewrite only the generated vocabulary files — snippets and grind.d.rhai — when this
        /// grind's differ; write and touch nothing else
        #[arg(long, conflicts_with = "template")]
        update: bool,
        /// Replace files that exist with other content
        #[arg(long)]
        force: bool,
    },

    /// Print the third-party components grind is built from, and their licences
    ///
    /// Every library compiled into grind's programs, the fonts it ships and the Rust standard
    /// library, each with its licence text — the same list every window's About shows.
    #[command(visible_alias = "licenses")]
    Licences {
        /// One line per component instead: name, version, licence and where it comes from
        #[arg(long)]
        list: bool,
    },

    /// Print your personal dictionary, or add a word to it or remove one
    ///
    /// The words every spelling check accepts, in every document and language, one per line in
    /// $XDG_CONFIG_HOME/grind/words. They are yours and never written into a document; every
    /// window's Personal Dictionary shows the same list.
    Words {
        /// Add this word
        #[arg(long, conflicts_with = "remove")]
        add: Option<String>,
        /// Remove this word
        #[arg(long)]
        remove: Option<String>,
    },

    /// Print your settings, or change one
    ///
    /// Your settings hold for every document and every window, and are never written into a
    /// document. They are in one text file, $XDG_CONFIG_HOME/grind/settings.kdl, which may be
    /// edited by hand. Each has a variable too, which outranks the file: GRIND_LOCALE for locale.
    ///
    /// With nothing given, prints each setting, its value and where that comes from: the
    /// variable, the file, the system or the default. A setting that cannot be read is named on
    /// standard error, with status 4; any other command refuses to run until it is put right.
    #[command(after_long_help = settings_help())]
    Settings {
        #[command(subcommand)]
        command: Option<SettingsCommand>,
    },

    /// Convert between file formats — package, flat file and .grind
    ///
    /// The format comes from the output extension: .ods or .odt for the package (a zip), .fods or
    /// .fodt for one flat XML file, .grind for the projection. A spreadsheet stays a spreadsheet
    /// and a text document a text document.
    ///
    /// Converting to a .grind and back gives the same document as far as grind understands it;
    /// anything grind does not understand is left out of the .grind, as it is from any conversion.
    /// The original bytes are kept only when the format does not change.
    Convert { file: PathBuf, out: PathBuf },
}

#[derive(Subcommand)]
pub(crate) enum SettingsCommand {
    /// Print the value of one setting
    Get {
        /// The setting, such as spelling.text
        key: String,
    },
    /// Change one setting
    Set {
        key: String,
        /// Its value; several for grammar.ignore, which they replace
        #[arg(allow_hyphen_values = true)]
        values: Vec<String>,
    },
    /// Take one setting out of the file, so that the system or the default answers again
    Unset { key: String },
}

/// Every setting, under `grind settings --help`.
fn settings_help() -> String {
    let mut out = "Settings:\n".to_owned();
    for setting in &grind_core::SETTINGS {
        let default = match setting.default {
            "" => String::new(),
            default => format!("; {default} when not set"),
        };
        let _ = write!(
            out,
            "  {}\n      {}\n      {}{default}\n",
            setting.key,
            setting.about,
            setting.takes.says()
        );
    }
    let languages: Vec<&str> = grind_spell::Language::ALL
        .iter()
        .map(|language| language.tag())
        .collect();
    let _ = write!(
        out,
        "\nThe languages with a dictionary are {}.",
        languages.join(", ")
    );
    out
}

/// The formats `sheet format` offers: `numfmt::preset`'s vocabulary, plus `general` for no format,
/// `datetime` for a date with a time, `duration` and `fraction`.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum Style {
    General,
    Number,
    Percent,
    Currency,
    Date,
    /// A date with a time
    Datetime,
    Time,
    /// Hours, minutes and seconds, the hours counting past a day: 37:30:00
    Duration,
    /// A whole number and a fraction: 3 1/2
    Fraction,
    Boolean,
    Text,
}

/// `fo:text-align` in the words a person uses; ODF's own values are `start` and `end`.
/// What `sheet paste --op` does with each pasted number and the cell under it.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum PasteOp {
    Add,
    Subtract,
    Multiply,
    Divide,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum VAlign {
    Top,
    Middle,
    Bottom,
}

/// One end of a chart's value axis: a number, or `None` for the data's own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScaleEnd(pub Option<f64>);

fn scale_end(text: &str) -> Result<ScaleEnd, String> {
    grind_sheet::ChartScale::parse(text).map(ScaleEnd)
}

/// The shapes `sheet chart-add --type` takes (`doc/chart-format.md`).
#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum ChartType {
    Bar,
    Line,
    Pie,
    Area,
}

/// Where `--legend` puts a chart's legend, or `none` — ODF's own words (`chart:legend-position`),
/// `end` being the right-hand side of a left-to-right chart.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum LegendArg {
    None,
    End,
    Bottom,
    Top,
    Start,
}

impl From<LegendArg> for Option<grind_sheet::ChartLegend> {
    fn from(legend: LegendArg) -> Self {
        match legend {
            LegendArg::None => None,
            LegendArg::End => Some(grind_sheet::ChartLegend::End),
            LegendArg::Bottom => Some(grind_sheet::ChartLegend::Bottom),
            LegendArg::Top => Some(grind_sheet::ChartLegend::Top),
            LegendArg::Start => Some(grind_sheet::ChartLegend::Start),
        }
    }
}

impl From<ChartType> for grind_sheet::ChartKind {
    fn from(t: ChartType) -> Self {
        match t {
            ChartType::Bar => grind_sheet::ChartKind::Bar,
            ChartType::Line => grind_sheet::ChartKind::Line,
            ChartType::Pie => grind_sheet::ChartKind::Pie,
            ChartType::Area => grind_sheet::ChartKind::Area,
        }
    }
}

/// What `sheet validate` has cells accept: one of these.
#[derive(clap::Args)]
#[group(id = "accepts", multiple = false, requires = "range")]
pub(crate) struct ValidateAccepts {
    /// One of these, each as it would be typed, and offer them
    #[arg(long, value_name = "ENTRY", num_args = 1..)]
    pub(crate) list: Vec<String>,
    /// One of the values of these cells or this name, and offer them: D1:D9, Data.A1:A20, colours
    #[arg(long, value_name = "RANGE")]
    pub(crate) from: Option<String>,
    /// A whole number: 1..100, '>=0', '!=7'
    #[arg(long, value_name = "TEST", allow_hyphen_values = true)]
    pub(crate) whole: Option<String>,
    /// Any number
    #[arg(long, value_name = "TEST", allow_hyphen_values = true)]
    pub(crate) decimal: Option<String>,
    /// A date: '>=2026-01-01', 2026-01-01..2026-12-31
    #[arg(long, value_name = "TEST")]
    pub(crate) date: Option<String>,
    /// A time of day: 08:00..17:30
    #[arg(long, value_name = "TEST")]
    pub(crate) time: Option<String>,
    /// Text that has so many characters: '<=20'
    #[arg(long, value_name = "TEST")]
    pub(crate) length: Option<String>,
    /// Anything while this formula is true, in ODF syntax: '[.B1]>[.C1]' (a leading = is allowed)
    #[arg(long, value_name = "CONDITION")]
    pub(crate) formula: Option<String>,
    /// Anything, which leaves only the text to say while such a cell is selected
    #[arg(long, requires = "help_text")]
    pub(crate) anything: bool,
}

/// `chart-add`/`chart-list`/`chart-remove`'s own `--sheet`/positional sheet argument,
/// defaulting to the first — the same default `a1::as_definition` gives a named range.
/// What `sheet find` and `sheet replace` share: how a needle matches, and where.
#[derive(clap::Args)]
pub(crate) struct SearchArgs {
    /// Match `Total` only, not `total` as well
    #[arg(long)]
    pub(crate) match_case: bool,
    /// The needle must be the cell's whole content, not a piece of it
    #[arg(long)]
    pub(crate) whole_cell: bool,
    /// Only this sheet; defaults to every sheet
    #[arg(long)]
    pub(crate) sheet: Option<String>,
    /// Only the cells in this range, e.g. B2:D40 or Notes.A1:A9 — a sheet named in it
    /// narrows the search to that sheet as well
    #[arg(long = "in", value_name = "RANGE")]
    pub(crate) within: Option<String>,
}

impl SearchArgs {
    pub(crate) fn resolve(
        &self,
        app: &App,
        needle: &str,
    ) -> Result<grind_sheet::find::Search, String> {
        let mut sheet = match &self.sheet {
            Some(name) => Some(a1::sheet(app, name).say()?),
            None => None,
        };
        let mut range = None;
        if let Some(within) = &self.within {
            let reference = a1::parse(within).say()?;
            let (on, start, end) = a1::resolve(app, &reference).say()?;
            // An unqualified range is on every sheet searched; a qualified one names its own.
            if reference.start.sheet.is_some() {
                if sheet.is_some_and(|sheet| sheet != on) {
                    return Err(format!("{within} is not on the sheet --sheet names"));
                }
                sheet = Some(on);
            }
            range = Some((start, end));
        }
        Ok(grind_sheet::find::Search {
            needle: needle.to_owned(),
            match_case: self.match_case,
            whole_cell: self.whole_cell,
            sheet,
            range,
        })
    }
}

fn sheet_starter(id: &str) -> Result<&'static grind_open::Starter, String> {
    starter(id, grind_core::DocumentKind::Spreadsheet)
}

fn text_starter(id: &str) -> Result<&'static grind_open::Starter, String> {
    starter(id, grind_core::DocumentKind::Text)
}

/// The starter of `kind` called `id`, or the ones there are.
fn starter(
    id: &str,
    kind: grind_core::DocumentKind,
) -> Result<&'static grind_open::Starter, String> {
    let mut of_kind = grind_open::STARTERS
        .iter()
        .filter(|starter| starter.kind == kind);
    of_kind
        .clone()
        .find(|starter| starter.id == id)
        .ok_or_else(|| {
            let ids: Vec<&str> = of_kind.by_ref().map(|starter| starter.id).collect();
            format!("expected {}", ids.join(" or "))
        })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use clap::{Arg, Command, CommandFactory as _};

    const LIST: &str = "tests/data/commands.txt";

    /// Every verb and flag, a line for each: what scripts are written against. A changed list
    /// rewrites the file and fails, so a renamed or removed one is a removed line to review — and,
    /// in a release, a breaking change (`doc/releasing.md` §1).
    #[test]
    fn the_verbs_and_flags_are_the_listed_ones() {
        // clap builds every verb in one frame, which a debug build's test thread has no room for.
        let now = std::thread::Builder::new()
            .stack_size(32 << 20)
            .spawn(|| {
                let mut now = Vec::new();
                list(&super::Cli::command(), "grind", &mut now);
                now
            })
            .unwrap()
            .join()
            .unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(LIST);
        let listed = std::fs::read_to_string(&path).unwrap_or_default();
        let written = now.join("\n") + "\n";
        if listed == written {
            return;
        }
        std::fs::write(&path, &written).unwrap();
        let now: BTreeSet<&str> = now.iter().map(String::as_str).collect();
        let gone: Vec<&str> = listed.lines().filter(|line| !now.contains(line)).collect();
        panic!(
            "cli/{LIST} was out of date and has been rewritten: review its diff and commit it. \
             Gone or changed, which breaks a script that used it:\n{}",
            gone.join("\n")
        );
    }

    /// `command`'s flags and positions, then its verbs'.
    fn list(command: &Command, path: &str, out: &mut Vec<String>) {
        out.push(path.to_owned());
        for alias in command.get_all_aliases() {
            out.push(format!("{path} (also {alias})"));
        }
        let positions = command.get_arguments().filter(|arg| arg.is_positional());
        for (n, arg) in positions.enumerate() {
            out.push(format!("{path} {}: {}", n + 1, spelled(arg)));
        }
        let mut flags: Vec<String> = (command.get_arguments())
            .filter(|arg| !arg.is_positional())
            .map(|arg| format!("{path} {}", spelled(arg)))
            .collect();
        flags.sort();
        out.extend(flags);
        let mut verbs: Vec<&Command> = command.get_subcommands().collect();
        verbs.sort_by_key(|verb| verb.get_name());
        for verb in verbs {
            list(verb, &format!("{path} {}", verb.get_name()), out);
        }
    }

    /// An argument as it is typed: `--paper <a4|a5>`, `-o --out <OUT>`, `[CELL]`, and whether it
    /// has to be there. A flag's value goes by the flag, so only what a script types is held.
    fn spelled(arg: &Arg) -> String {
        let mut names: Vec<String> = Vec::new();
        names.extend(arg.get_short().map(|short| format!("-{short}")));
        names.extend(arg.get_long().map(|long| format!("--{long}")));
        for alias in arg.get_all_aliases().unwrap_or_default() {
            names.push(format!("--{alias}"));
        }
        if arg.get_action().takes_values() {
            let choices: Vec<String> = (arg.get_possible_values().iter())
                .map(|value| value.get_name().to_owned())
                .collect();
            names.push(match (arg.is_positional(), choices.is_empty()) {
                (_, false) => format!("<{}>", choices.join("|")),
                (true, true) => format!("<{}>", arg.get_id().as_str().to_uppercase()),
                (false, true) => "<…>".to_owned(),
            });
        }
        if arg.is_required_set() {
            names.push("(required)".to_owned());
        }
        names.join(" ")
    }
}
