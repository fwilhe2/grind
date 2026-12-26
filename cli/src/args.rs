// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line as clap parses it: every subcommand, its arguments and their values. Every
//! `///` here is `--help` text, written for the person running the command.
#![allow(
    clippy::doc_markdown,
    reason = "these doc comments are printed by --help, where a backtick is a character"
)]

use super::{
    App, Format, Parser, PathBuf, Say, Subcommand, ValueEnum, a1, delimiter, init, locale, paper,
    style,
};
use std::fmt::Write as _;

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

/// `grind text`: deliberately narrower than `grind sheet` (`doc/text-core.md`).
#[derive(Subcommand)]
pub(crate) enum TextCommand {
    /// Convert a Word document into an ODF text document
    ///
    /// Reads `.docx`; grind does not write Word documents. Nothing is fetched and no macro runs.
    /// The result is an ordinary ODF document, which every other command then works on.
    Import {
        /// The Word document to read
        input: PathBuf,
        /// Where to write the ODF document: .odt for a package, anything else (.fodt by
        /// convention) for one flat XML file
        output: PathBuf,
        /// Overwrite the output if it already exists
        #[arg(long)]
        force: bool,
        /// Fail with status 4, and write nothing, if the conversion lost anything at all. The
        /// report is printed either way, so it says what.
        #[arg(long)]
        strict: bool,
    },

    /// Create an empty document
    ///
    /// The file format comes from the extension: .odt writes a zip, .grind the projection, and
    /// anything else — including a name with no extension — one flat XML file that git diff can
    /// read.
    New {
        file: PathBuf,
        /// Overwrite the file if it already exists
        #[arg(long)]
        force: bool,
        /// Start from a ready-made document rather than an empty page: letter or meeting-notes
        #[arg(long, value_name = "STARTER", value_parser = text_starter)]
        from: Option<&'static grind_open::Starter>,
    },

    /// Print the document as plain text, one block per line
    View {
        file: PathBuf,
        /// Blocks to print, e.g. p2 or p2:p9; defaults to the whole document
        range: Option<String>,
        /// Prefix each line with its address and kind
        #[arg(long)]
        marks: bool,
        /// Show where each bookmark sits, inline
        ///
        /// A bookmark adds no characters, so nothing in the text shows it otherwise. Cannot be
        /// combined with --width.
        #[arg(long, conflicts_with = "width")]
        names: bool,
        /// Wrap at this many characters
        #[arg(long, value_name = "COLUMNS")]
        width: Option<u32>,
    },

    /// Move a caret by lines, or to the ends of its line, and print where it lands
    ///
    /// Down-arrow, Up-arrow, Home and End, from a script. Lines depend on a width, counted here in
    /// characters: `--width 40` means forty.
    Caret {
        file: PathBuf,
        /// Where the caret is now, e.g. p3+12, #intro+5 or §2.1
        at: String,
        /// Move down this many lines (negative moves up)
        #[arg(long, allow_negative_numbers = true, value_name = "LINES")]
        down: Option<i32>,
        /// Move to the start of the caret's own line
        #[arg(long, conflicts_with_all = ["down", "end"])]
        home: bool,
        /// Move to the end of the caret's own line
        #[arg(long, conflicts_with_all = ["down", "home"])]
        end: bool,
        /// Wrap at this many characters; without it the block is one line
        #[arg(long, value_name = "COLUMNS", default_value = "0")]
        width: u32,
    },

    /// Print one block
    Get {
        file: PathBuf,
        /// Block address, e.g. p3, #intro or §2.1
        at: String,
    },

    /// Replace a block's text, keeping its kind and its style
    ///
    /// Bookmarks on the block are kept.
    Set {
        file: PathBuf,
        /// Block address, e.g. p3, #intro or §2.1
        at: String,
        /// The new text; "-" reads it from stdin
        #[arg(allow_hyphen_values = true)]
        text: String,
    },

    /// Insert text at a caret, without disturbing the rest of the block
    ///
    /// What typing does, where `set` replaces a whole block. The text takes the formatting of the
    /// text at the caret.
    ///
    /// With --markdown, the notation is read as it is typed: `**bold**` becomes bold and its
    /// markers go, as do `*italic*`, `__underline__`, `~~struck~~` and `` `code` ``; `# ` at the
    /// front of a block makes it a heading, `- ` a list item and `1. ` a numbered one, and ```
    /// fences a code paragraph. One undo step for the whole text.
    Type {
        file: PathBuf,
        /// Where it goes, e.g. p3+12 — an address with no offset means the front of its block
        at: String,
        /// The text; "-" reads it from stdin
        #[arg(allow_hyphen_values = true)]
        text: String,
        /// Read **bold**, *italic*, __underline__, ~~struck~~, `code`, "# " and ``` as they land,
        /// and set quotes, -- and ... as the paragraph's language writes them, as typing does
        #[arg(long)]
        markdown: bool,
    },

    /// Insert a table, or print the one at an address
    ///
    /// A cell of a table holds blocks — paragraphs, headings, lists — so every other command works
    /// inside a table unchanged: `p12` is the twelfth block whether it is in a table or not. A new
    /// table has an empty paragraph in every cell, inserted in one undo step.
    ///
    /// With --cells the table arrives filled, the way a table pasted from another program does:
    /// tab-separated rows, one per line, or HTML holding a table, as a spreadsheet or a web page
    /// puts it on the clipboard.
    ///
    /// table-width sets its column widths, table-merge merges cells and table-header repeats its
    /// first rows on every page. Borders cannot be set; ones a document already has are kept.
    Table {
        file: PathBuf,
        /// Where it goes, e.g. p3 — omit to append to the end of the document
        at: Option<String>,
        /// Print the table at the address instead of inserting one
        #[arg(long, conflicts_with_all = ["rows", "columns", "name", "after", "cells"])]
        show: bool,
        /// Insert after the address rather than before it
        #[arg(long)]
        after: bool,
        /// How many rows
        #[arg(long, default_value_t = 2)]
        rows: u32,
        /// How many columns
        #[arg(long, default_value_t = 2)]
        columns: u32,
        /// The table's name, which is its identity; generated when omitted
        #[arg(long)]
        name: Option<String>,
        /// What the cells hold, in place of --rows and --columns: tab-separated rows, one per
        /// line, or an HTML table; "-" reads them from stdin
        #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["rows", "columns"])]
        cells: Option<String>,
    },

    /// Make a table's first rows its header rows, which repeat on every page it goes on over
    ///
    /// `text table-header report.odt p12` marks the first row of the table `p12` is in, and 0 rows
    /// marks none.
    TableHeader {
        file: PathBuf,
        /// Any block in the table, e.g. p12
        at: String,
        /// How many rows from the top
        #[arg(default_value_t = 1)]
        rows: u32,
    },

    /// Set how wide a table's column is, or make its columns equally wide
    ///
    /// `text table-width report.odt p12 1 3cm` makes the first column of the table `p12` is in 3 cm
    /// wide. The table keeps its width: the next column gives or takes the difference, and the one
    /// before the last does for the last. `--equal` makes every column as wide as the others, and
    /// with neither the widths are listed.
    TableWidth {
        file: PathBuf,
        /// Any block in the table, e.g. p12
        at: String,
        /// Which column, counting from 1
        #[arg(requires = "width", value_parser = clap::value_parser!(u32).range(1..))]
        column: Option<u32>,
        /// Its new width, e.g. 3cm
        width: Option<String>,
        /// Make the columns equally wide
        #[arg(long, conflicts_with = "column")]
        equal: bool,
    },

    /// Merge cells of a table into one — or with `--unmerge`, take a merge away
    ///
    /// `text table-merge report.odt p12:p15` makes one cell of the rectangle between the cells
    /// p12 and p15 are in, and of any merged cell it would cut. What the cells hold follows each
    /// other in reading order, empty ones left out. `--unmerge` with a block of a merged cell makes
    /// it several again, with everything it holds in the first.
    TableMerge {
        file: PathBuf,
        /// The first and the last cell, by a block in each, e.g. p12:p15
        range: String,
        /// Take away the merge the range starts in instead
        #[arg(long)]
        unmerge: bool,
    },

    /// Insert empty rows or columns into a table
    ///
    /// `text table-insert report.odt p12 below` puts a row below the one the cell p12 is in, and
    /// a range such as p12:p15 as many as its cells cover. The new ones look like the row or column
    /// beside them, a merged cell they go through grows, and the table keeps its width. Refused in
    /// a document with a table that calculates.
    TableInsert {
        file: PathBuf,
        /// A block in the table, or the first and the last of several cells, e.g. p12:p15
        range: String,
        /// Which side of them
        #[arg(value_enum)]
        side: Side,
    },

    /// Delete rows or columns of a table, and all they hold
    ///
    /// `text table-delete report.odt p12 rows` takes out the row the cell p12 is in. A merged cell
    /// that goes on past it shrinks and keeps what it says; the table goes with its last row or
    /// column. Refused in a document with a table that calculates.
    TableDelete {
        file: PathBuf,
        /// A block in the table, or the first and the last of several cells, e.g. p12:p15
        range: String,
        #[arg(value_enum)]
        lines: Lines,
    },

    /// Import Markdown (CommonMark) into the document
    ///
    /// Headings, paragraphs, nested lists, bold, italic, strikethrough, `code`, links, fenced
    /// code, pipe tables and pictures become what they are in the document. A picture is embedded
    /// from a `data:` URI or a relative path beside the Markdown file — never an absolute path or
    /// a URL — and becomes its alt text when it cannot be found. Rules and raw HTML are dropped,
    /// and an ordered list becomes a bulleted one. One undo step. `-` reads standard input, whose
    /// pictures can only be `data:` URIs.
    ImportMd {
        file: PathBuf,
        /// The markdown file, or - for stdin
        source: String,
        /// Insert before this block, e.g. p3 — omit to append to the end
        at: Option<String>,
        /// Insert after the address rather than before it
        #[arg(long)]
        after: bool,
    },

    /// Export the document, or a range of it, as Markdown (CommonMark)
    ///
    /// Underline, colour, size, bookmarks and picture sizes have no Markdown spelling and are left
    /// out. A table's first row becomes its header. Prints to stdout unless --out names a file.
    ///
    /// Each picture is written as a file beside the Markdown — for `notes.md`, in `notes.images/`,
    /// or in --images-dir — named for its content, so an unchanged document exports to unchanged
    /// files. --inline-images puts them in the Markdown as `data:` URIs instead, which is what
    /// stdout gets unless --images-dir is given.
    ExportMd {
        file: PathBuf,
        /// A block range, e.g. p3:p9 or §2 for a whole section — omit for everything
        range: Option<String>,
        /// Write to this file instead of stdout
        #[arg(long)]
        out: Option<PathBuf>,
        /// Where the pictures go, relative to the Markdown file, e.g. pictures
        #[arg(long, value_name = "DIR", conflicts_with = "inline_images")]
        images_dir: Option<String>,
        /// Put the pictures in the markdown as data: URIs rather than files beside it
        #[arg(long)]
        inline_images: bool,
    },

    /// Give a picture its alternative text — what a screen reader says and markdown's `![alt]`
    ///
    /// The address is the picture's own position, e.g. p4+0 for a picture at the front of p4.
    /// `--description` is the longer text (`svg:desc`); both are replaced, so a picture given
    /// no `--description` has none, and an empty title removes the short one.
    Alt {
        file: PathBuf,
        /// The picture's position, e.g. p4+0
        at: String,
        /// The short text (`svg:title`)
        title: String,
        /// The long text (`svg:desc`)
        #[arg(long)]
        description: Option<String>,
    },

    /// Give a picture a new size
    ///
    /// The address is the picture's own position, e.g. p4+0. Both lengths are given, e.g.
    /// `--width 8cm --height 6cm`; nothing else about the picture changes.
    ResizeImage {
        file: PathBuf,
        /// The picture's position, e.g. p4+0
        at: String,
        /// Its new width, e.g. 8cm
        #[arg(long)]
        width: String,
        /// Its new height, e.g. 6cm
        #[arg(long)]
        height: String,
    },

    /// Move a picture to another place in the text
    ///
    /// The picture at FROM goes to the caret TO, both addresses such as p4+0 and p9+12. A
    /// paragraph that held only the picture goes with it.
    MoveImage {
        file: PathBuf,
        /// The picture's position, e.g. p4+0
        from: String,
        /// Where it goes, e.g. p9+12
        to: String,
    },

    /// Export the document as a PDF, ready to print
    ///
    /// A PDF/A-2b file, the archival form every viewer opens. Laid out on the page the document
    /// states — or on `--paper` — in the fonts it names, or their metric-compatible twins, or the
    /// bundled Liberation faces; the report says which. A character none of them has prints as
    /// an empty box.
    /// Paper is ISO 216 only: `a4`, `a5`, `a3-landscape`, …. The same document always writes
    /// the same bytes.
    ExportPdf {
        file: PathBuf,
        /// Where to write the PDF
        out: PathBuf,
        /// Print on this paper instead of the document's own page, e.g. a4 or a5-landscape
        #[arg(long, value_parser = paper)]
        paper: Option<grind_core::page::PageGeometry>,
        /// The PDF's title when the document states none (`grind meta --title` sets one) — the
        /// file name without its extension when neither does
        #[arg(long)]
        title: Option<String>,
        /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
        #[arg(long)]
        bundled_fonts: bool,
        /// Leave out what the document says about itself: no title, author, subject, keywords
        /// or language, and a fixed date
        #[arg(long, conflicts_with = "title")]
        without_properties: bool,
    },

    /// List the pages the document prints on: where each begins and ends
    ///
    /// One line per page — its number, the first character on it and one past the last, as
    /// addresses `grind text get` takes. Typeset exactly as `export-pdf` typesets, so these are
    /// the PDF's own page breaks.
    Pages {
        file: PathBuf,
        /// Lay out on this paper instead of the document's own page, e.g. a4 or a5-landscape
        #[arg(long, value_parser = paper)]
        paper: Option<grind_core::page::PageGeometry>,
        /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
        #[arg(long)]
        bundled_fonts: bool,
    },

    /// Print where on its page a caret is
    ///
    /// The page, from 1, then the caret's x, the top of its line and the line's height, in
    /// points from the page's top-left corner. Typeset exactly as `export-pdf` typesets.
    Locate {
        file: PathBuf,
        /// A caret, e.g. p3+12 — or a bare address for a block's start
        at: String,
        /// Lay out on this paper instead of the document's own page, e.g. a4 or a5-landscape
        #[arg(long, value_parser = paper)]
        paper: Option<grind_core::page::PageGeometry>,
        /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
        #[arg(long)]
        bundled_fonts: bool,
    },

    /// Print the caret a point on a page means — what a click there would select
    ///
    /// The nearest line's nearest character, so a point in a margin or under the last line
    /// still answers. Printed as an address `grind text get` takes.
    Hit {
        file: PathBuf,
        /// Which page, from 1
        #[arg(long, default_value_t = 1)]
        page: usize,
        /// How far right of the page's left edge, in points
        x: f32,
        /// How far below its top edge, in points
        y: f32,
        /// Lay out on this paper instead of the document's own page, e.g. a4 or a5-landscape
        #[arg(long, value_parser = paper)]
        paper: Option<grind_core::page::PageGeometry>,
        /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
        #[arg(long)]
        bundled_fonts: bool,
    },

    /// Draw one page as a PNG — the print preview, exactly as the PDF prints it
    Preview {
        file: PathBuf,
        /// Where to write the PNG
        out: PathBuf,
        /// Which page, from 1
        #[arg(long, default_value_t = 1)]
        page: usize,
        /// Resolution in dots per inch; 96 is a screen at 100%
        #[arg(long, default_value_t = 96.0)]
        dpi: f32,
        /// Lay out on this paper instead of the document's own page, e.g. a4 or a5-landscape
        #[arg(long, value_parser = paper)]
        paper: Option<grind_core::page::PageGeometry>,
        /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
        #[arg(long)]
        bundled_fonts: bool,
    },

    /// Insert an image at a caret, from a file on disk, or replace the one there
    ///
    /// The image counts as one character position. The MIME type is guessed from the file's
    /// extension unless --mime gives it; --width and --height are lengths such as `5cm`, and both
    /// are optional. With --replace, the picture at that position gets the new one in its place:
    /// as wide as it was, as tall as the new picture's shape makes it, its alternative text kept.
    Image {
        file: PathBuf,
        /// Where it goes, e.g. p3+12 — an address with no offset means the front of its block
        at: String,
        /// The picture to embed
        #[arg(long, value_name = "PATH")]
        from: PathBuf,
        /// Override the guessed MIME type, e.g. image/jpeg
        #[arg(long, value_name = "TYPE")]
        mime: Option<String>,
        /// Width, e.g. 5cm
        #[arg(long)]
        width: Option<String>,
        /// Height, e.g. 5cm
        #[arg(long)]
        height: Option<String>,
        /// Replace the picture at that position instead of inserting one
        #[arg(long, conflicts_with_all = ["width", "height"])]
        replace: bool,
    },

    /// Erase a range of characters, leaving the blocks that hold them
    ///
    /// `delete` removes blocks; this removes text. A range that crosses a block boundary
    /// closes the boundary up, leaving one block that keeps the first one's kind and style —
    /// one undo step, however many blocks it spanned.
    Erase {
        file: PathBuf,
        /// Characters, e.g. p3+12:p3+20 — a bare address is that block's whole text
        range: String,
    },

    /// Split a block in two at a caret
    ///
    /// The Return key. The second half keeps the first's kind and style, except that a heading
    /// split at its very end leaves a body paragraph behind it. On an empty list item it ends the
    /// list instead, as a second Return after the last item does.
    Split {
        file: PathBuf,
        /// Where to cut, e.g. p3+12
        at: String,
    },

    /// Start a page: split a paragraph there, or begin one at a paragraph
    ///
    /// The Ctrl+Enter key. At a position inside a paragraph (p3+12) the paragraph is split and
    /// the second part starts a page; at a whole paragraph (p3) that paragraph starts one. Written
    /// as LibreOffice writes it, so the break is the same one there.
    Break {
        file: PathBuf,
        /// Where, e.g. p3+12 to split there, or p3 for the whole paragraph
        at: String,
        /// Take the page break before that paragraph away instead
        #[arg(long)]
        remove: bool,
    },

    /// Set the page the document is set on: paper, orientation and margins
    ///
    /// With nothing to set, prints the page as it is. The paper's size replaces the page's and
    /// keeps its margins; lengths take a unit, e.g. 2cm or 15mm. Written where LibreOffice keeps
    /// the page, changing nothing else there.
    PageSetup {
        file: PathBuf,
        /// The paper, e.g. a4 or a5-landscape
        #[arg(long, value_parser = paper)]
        paper: Option<grind_core::page::PageGeometry>,
        /// The longer edge across
        #[arg(long, conflicts_with = "portrait")]
        landscape: bool,
        /// The longer edge down
        #[arg(long)]
        portrait: bool,
        /// All four margins, e.g. 2cm
        #[arg(long)]
        margins: Option<String>,
        #[arg(long)]
        top: Option<String>,
        #[arg(long)]
        bottom: Option<String>,
        #[arg(long)]
        left: Option<String>,
        #[arg(long)]
        right: Option<String>,
    },

    /// Join a block with the one after it
    ///
    /// The Backspace key, seen from the block above it. The first block's kind and style are
    /// the ones that survive.
    Join {
        file: PathBuf,
        /// The first of the two, e.g. p3
        at: String,
    },

    /// Print the document as its projection — the plain-text form
    ///
    /// The same text a `.grind` file holds, and what each window's source view shows. Every
    /// command here also reads a `.grind` file directly.
    Project {
        file: PathBuf,
        /// Print what each stretch of the text is instead: one `kind<TAB>start<TAB>end` line per
        /// token
        #[arg(long, conflicts_with = "anchors")]
        tokens: bool,
        /// Print where each block is instead: one `address<TAB>line<TAB>start<TAB>end` line per
        /// address
        ///
        /// A block appears once for every way it can be addressed, so one line may be several
        /// rows: p12, #bookmark and §2.1.3 can all name the same paragraph.
        #[arg(long)]
        anchors: bool,
        /// With --anchors, for a .grind file: positions in the file as written
        ///
        /// A .grind somebody wrote has its own comments and alignment, so its lines are not the
        /// ones `project` prints. This gives each address's place in the file itself.
        #[arg(long, requires = "anchors")]
        as_read: bool,
    },

    /// Insert a block before an address, or at the end
    Insert {
        file: PathBuf,
        /// Where it goes; omit to append to the end of the document
        at: Option<String>,
        /// The text; "-" reads it from stdin
        #[arg(long, allow_hyphen_values = true, default_value = "")]
        text: String,
        /// Insert after the address rather than before it
        #[arg(long)]
        after: bool,
        /// Make it a heading at this outline level
        #[arg(long, value_name = "LEVEL", conflicts_with = "list")]
        heading: Option<u32>,
        /// Make it a list item at this nesting depth
        #[arg(long, value_name = "DEPTH", num_args = 0..=1, default_missing_value = "1")]
        list: Option<u32>,
        /// Number the list item rather than giving it a bullet
        #[arg(long, requires = "list")]
        numbered: bool,
    },

    /// Delete a block or a range of them
    Delete {
        file: PathBuf,
        /// Blocks to delete, e.g. p3 or p3:p7
        range: String,
    },

    /// Move a range of blocks so that it starts at an address
    ///
    /// With outline addresses this moves whole sections: `grind text move report.fodt §3.2 §1`
    /// moves section 3.2, however long, to before section 1.
    Move {
        file: PathBuf,
        /// Blocks to move, e.g. p3:p7 — or a heading address, which moves its whole section
        range: String,
        /// Where they land, e.g. p1
        to: String,
    },

    /// Set or clear the named paragraph style of a range of blocks
    Style {
        file: PathBuf,
        /// Blocks, e.g. p3 or p3:p7
        range: String,
        /// The style name, e.g. Heading_20_1; omit to clear
        #[arg(long)]
        style: Option<String>,
    },

    /// Change what kind of block this is — paragraph, heading or list item
    Kind {
        file: PathBuf,
        /// Block address
        at: String,
        /// Outline level for a heading
        #[arg(long, value_name = "LEVEL", conflicts_with = "list")]
        heading: Option<u32>,
        /// Nesting depth for a list item
        #[arg(long, value_name = "DEPTH", num_args = 0..=1, default_missing_value = "1")]
        list: Option<u32>,
        /// Number the list item rather than giving it a bullet
        #[arg(long, requires = "list")]
        numbered: bool,
    },

    /// Make a range of blocks a list, bulleted or numbered
    ///
    /// A block already in a list switches that whole list between bullets and numbers: every item
    /// beside it, but not the lists nested in them.
    List {
        file: PathBuf,
        /// Blocks, e.g. p3 or p3:p7
        range: String,
        /// Numbers rather than bullets
        #[arg(long)]
        numbered: bool,
    },

    /// Print every footnote and endnote: where it is cited, its class, its mark and its text
    Notes { file: PathBuf },

    /// Cite a new footnote, or with --endnote an endnote, holding some text
    ///
    /// Every note is numbered again, as LibreOffice numbers them, in the same undo step. The
    /// note's text is changed afterwards with type, set, erase, split and format at an address
    /// such as p12+40/p1+0, and erasing its number deletes it. Not in a table cell, whose
    /// footnotes LibreOffice does not print, nor in a Markdown document.
    Note {
        file: PathBuf,
        /// Where its number goes, e.g. p3+12
        at: String,
        /// The note's text; "-" reads it from stdin
        #[arg(allow_hyphen_values = true)]
        text: String,
        /// An endnote, set after the text, rather than a footnote at the foot of its page
        #[arg(long)]
        endnote: bool,
    },

    /// Print every heading, its level and the address that finds it again
    Outline {
        file: PathBuf,
        /// Only headings whose text or address contains this
        #[arg(long)]
        filter: Option<String>,
    },

    /// Set how a span of characters looks — bold, italic, a font, a size
    ///
    /// Direct formatting, as a toolbar's B and I buttons apply it. It replaces rather than adds,
    /// so `grind text format p3` with no options makes that paragraph plain again; use --show
    /// first to read the current formatting. Named character styles are left alone (see `grind
    /// text style`).
    Format {
        file: PathBuf,
        /// Characters, e.g. p3+12:p3+20 — or a bare address for a whole block
        range: String,
        /// Print the formatting of the range instead of setting any
        #[arg(long, conflicts_with_all = [
            "bold", "italic", "underline", "strike", "font", "size", "color", "background",
        ])]
        show: bool,
        #[arg(long)]
        bold: bool,
        #[arg(long)]
        italic: bool,
        #[arg(long)]
        underline: bool,
        /// Strike the text through
        #[arg(long)]
        strike: bool,
        /// Font family, e.g. Georgia
        #[arg(long, value_name = "FAMILY")]
        font: Option<String>,
        /// Font size, e.g. 14pt
        #[arg(long)]
        size: Option<String>,
        /// Text colour: a palette name (navy, red, silver, …) or #rrggbb
        #[arg(long, value_parser = style::color)]
        color: Option<String>,
        /// Highlight behind the text: a palette name, #rrggbb, or "transparent"
        #[arg(long, value_parser = style::color)]
        background: Option<String>,
    },

    /// Link text to a URL or a bookmark, unlink it, or show the link that is there
    ///
    /// With a target, every character in the range links to it — formatting untouched. At a
    /// bare caret (`p3+5`) it retargets the whole link the caret touches, or with none there
    /// puts the target in as its own linked text. `--remove` unlinks the range, or the whole
    /// link at a caret. With neither, prints the link as `<range>\t<target>` — at a caret the
    /// whole link around it, over a range the one target every character agrees on.
    Link {
        file: PathBuf,
        /// Characters, e.g. p3+12:p3+20, a bare address for a whole block, or a caret
        range: String,
        /// A URL, or #name for a bookmark in this document
        #[arg(conflicts_with = "remove")]
        target: Option<String>,
        /// Unlink the range, or the link at a caret
        #[arg(long)]
        remove: bool,
    },

    /// Say what a caret or a range is, and what can be done with it
    ///
    /// The kind of block it starts in, how many words and characters a range holds and how many
    /// blocks it spans, the table cell and the link it is in, a picture's description, which
    /// of bold, italic, underline, strikethrough and code are on, off or mixed, and the verbs
    /// that apply, most likely first.
    Inspect {
        file: PathBuf,
        /// A caret (p3+5), characters (p3+12:p3+20) or a bare address for a whole block
        range: String,
    },

    /// Check the document for problems
    ///
    /// A skipped heading level, a link to a bookmark that does not exist, a style name the
    /// document never declares, and anything a `.grind` of it would leave out. Nothing is written.
    /// Exits with status 4 when it finds an error.
    Lint {
        file: PathBuf,
        /// Report the house-style hints too, which are off by default
        #[arg(long)]
        hints: bool,
        /// Silence one rule, by id; repeatable
        #[arg(long, value_name = "RULE")]
        off: Vec<String>,
        /// List the rules instead of running them
        #[arg(long)]
        rules: bool,
    },

    /// Print every block carrying a style of its own — why one paragraph looks different from the
    /// others
    Formatting { file: PathBuf },

    /// Print every occurrence of some text, with the address of each
    ///
    /// Footnotes and endnotes are searched too: a hit in one is addressed as the place of its
    /// number, a slash and the place in the note (p12+40/p1+3), as `type` and `get` take it.
    Find {
        file: PathBuf,
        #[arg(allow_hyphen_values = true)]
        needle: String,
        /// Match `Appendix` when asked for `appendix` — what a find bar does by default
        #[arg(short, long)]
        ignore_case: bool,
    },

    /// Replace every occurrence of some text, in footnotes and endnotes too
    Replace {
        file: PathBuf,
        #[arg(allow_hyphen_values = true)]
        needle: String,
        #[arg(allow_hyphen_values = true)]
        replacement: String,
    },

    /// Print every misspelt word, with its address
    ///
    /// Footnotes and endnotes cited in the blocks are checked too, a word in one addressed as
    /// p12+40/p1+3: the place of its number, a slash, and the place in the note.
    /// A word any of the dictionaries knows is accepted, unless --language names one, which is
    /// then the only one checked. Suggestions come from the document's own language — the one it
    /// states, else the one whose dictionary knows most of its words — which is printed to stderr.
    /// Words in your personal dictionary ($XDG_CONFIG_HOME/grind/words, one per line) are
    /// accepted; --add puts one there. Nothing is written to the document.
    Spell {
        #[arg(required_unless_present = "add")]
        file: Option<PathBuf>,
        /// Blocks to check, e.g. p3 or p3:p9 — the whole document when left out
        range: Option<String>,
        /// The language to check in: en, de, fr, es, it, pt or pl, or any tag of one (de-AT,
        /// en_GB.UTF-8)
        #[arg(long, value_name = "LANG")]
        language: Option<String>,
        /// Print what each word might have been, best first
        #[arg(long)]
        suggest: bool,
        /// Add a word to your own list instead of checking anything
        #[arg(long, value_name = "WORD", conflicts_with_all = ["range", "language", "suggest"])]
        add: Option<String>,
    },

    /// Print what the grammar checker finds, one finding a line
    ///
    /// Each line is where the finding starts, its rule, its kind (grammar, punctuation,
    /// typography or style), the text it covers, what is wrong, and what it might be instead.
    /// `grind text correct` takes the address, the covered text and a replacement. Footnotes and
    /// endnotes cited in the blocks are checked too, a finding in one addressed as p12+40/p1+3.
    /// Each
    /// paragraph is checked in the language the document states, else the one its common words
    /// suggest. Nothing is written to the document.
    Grammar {
        file: PathBuf,
        /// Blocks to check, e.g. p3 or p3:p9 — the whole document when left out
        range: Option<String>,
        /// Add the style suggestions, which are off by default
        #[arg(long)]
        picky: bool,
    },

    /// Replace one misspelt word — what picking a suggestion does
    ///
    /// The word is named as well as placed, so a correction aimed at text that has since
    /// changed is refused rather than overwriting whatever is there now. Keeps the word's
    /// formatting; one undo step.
    Correct {
        file: PathBuf,
        /// Where the word starts, e.g. p3+12 — as `grind text spell` prints it
        at: String,
        /// The word that is there now
        word: String,
        /// What it should be
        with: String,
    },

    /// Put a bookmark on a block, list them, or delete one
    ///
    /// A bookmark moves with the text, so #intro keeps meaning the same place after an edit above
    /// it.
    Name {
        file: PathBuf,
        /// The bookmark name; omit to list them all
        name: Option<String>,
        /// Where it goes
        at: Option<String>,
        /// Remove it instead
        #[arg(long)]
        delete: bool,
    },

    /// Count blocks, headings, words and characters
    Words { file: PathBuf },

    /// Insert a table of contents, or update the ones there are
    ///
    /// With an address, a table of contents goes before that block: a title, then every heading
    /// down to --levels, each with the number of the page it is printed on and a link to it.
    /// Without one, every table of contents in the document is made again from its headings as
    /// they are now. `export-pdf`, `preview` and `pages` bring the page numbers up to date
    /// without saving.
    Contents {
        file: PathBuf,
        /// Where it goes, e.g. p3 — before that block
        at: Option<String>,
        /// How many heading levels it lists
        #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=10))]
        levels: u32,
        /// The title above it
        #[arg(long, default_value = "Contents")]
        title: String,
        /// Number the pages as set in only the fonts built into grind
        #[arg(long)]
        bundled_fonts: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Convert an Excel workbook into an ODF spreadsheet
    ///
    /// Reads `.xlsx` and `.xlsm`; grind does not write Excel files. Nothing is calculated: Excel's
    /// cached values are kept as they are, and `grind sheet recalc` recalculates when you want it
    /// to. The result is an ordinary ODF document, which every other command then works on.
    Import {
        /// The workbook to read
        input: PathBuf,
        /// Where to write the ODF document: .ods for a package, anything else (.fods by
        /// convention) for one flat XML file
        output: PathBuf,
        /// Overwrite the output if it already exists
        #[arg(long)]
        force: bool,
        /// Fail with status 4, and write nothing, if the conversion lost anything at all — a construct, a
        /// formula, a piece of a format or a look, a defined name, a sheet's spelling. The
        /// report is printed either way, so it says what.
        #[arg(long)]
        strict: bool,
    },

    /// Create an empty document
    ///
    /// The file format comes from the extension: .ods writes a zip, .grind the projection, and
    /// anything else — including a name with no extension — one flat XML file that git diff can
    /// read.
    New {
        file: PathBuf,
        /// Overwrite the file if it already exists
        #[arg(long)]
        force: bool,
        /// The document's own locale, e.g. de-DE — how it spells its numbers (`sheet locale`).
        /// Defaults to the setting locale, then the system's (LANG)
        #[arg(long, value_parser = locale)]
        locale: Option<grind_sheet::locale::Locale>,
        /// Start from a ready-made document rather than an empty sheet: budget or
        /// shared-expenses, its formulas calculated
        #[arg(long, value_name = "STARTER", value_parser = sheet_starter)]
        from: Option<&'static grind_open::Starter>,
    },

    /// Print or set the document's own locale — how it spells its numbers
    ///
    /// `sheet locale book.fods de-DE` makes every number with no format, and every format that
    /// names no locale of its own, read `1.234,5`; a number typed afterwards is read the same
    /// way (`1,5` is one and a half). A format that names its own locale keeps it. `--clear`
    /// takes the document's away again, and with neither it prints the one it has, or `none`,
    /// and beside it a number spelled that way. A number typed in the other spelling where this
    /// one cannot be meant — `1.5` in a German document — is read that way, and `set` says so.
    Locale {
        file: PathBuf,
        /// A language, and optionally a country: de-DE, fr, pt-BR
        #[arg(value_parser = locale)]
        tag: Option<grind_sheet::locale::Locale>,
        /// State no locale at all
        #[arg(long, conflicts_with = "tag")]
        clear: bool,
    },

    /// Spell every number one way: formats in another locale, and numbers stored as text
    ///
    /// Makes every number format whose own locale spells numbers differently follow the
    /// document's (--to sets the document's first), and turns into numbers the text cells
    /// `grind lint` reports as number-as-text — 1,5 in a document that writes 1.5, or 12.5 typed
    /// as text among numbers. Text such as 1.234 is a thousand times different one way or the
    /// other, so it is left as it is and listed. One undo step; --dry-run shows what it would do.
    NormalizeLocale {
        file: PathBuf,
        /// Set the document's own locale first, e.g. de-DE, or none
        #[arg(long, value_name = "LOCALE")]
        to: Option<String>,
        /// Recalculate the document in the same undo step, unless that would spoil a cell
        #[arg(long)]
        recalc: bool,
    },

    /// Print one cell
    ///
    /// Prints what the cell displays — its number format applied, so a date prints as a
    /// date. `--raw` prints the stored value instead.
    Get {
        file: PathBuf,
        /// Cell address, e.g. A1 or Data.B2
        address: String,
        /// Print the formula source instead of the value
        #[arg(long)]
        formula: bool,
        /// Print what an editor would show: the text that, set again, changes nothing
        #[arg(long, conflicts_with = "formula")]
        input: bool,
        /// Print a formula's calculated, formatted result rather than its source
        #[arg(long, conflicts_with_all = ["formula", "input"])]
        value: bool,
        /// Print the stored value rather than the formatted display text
        #[arg(long)]
        raw: bool,
    },

    /// Print a rectangle of values, tab-separated
    ///
    /// --roles, --names, --formulas and --findings print something else about each cell instead:
    /// what kind of cell it is, which name refers to it, the formula that computes it, and what
    /// `lint` finds wrong with it. None of them changes the file. `--format json` carries every
    /// column at once.
    View {
        file: PathBuf,
        /// Range to print; defaults to everything the sheet uses
        address: Option<String>,
        /// Stop after this many rows
        #[arg(long, default_value_t = 40)]
        max_rows: u32,
        /// Print stored values rather than formatted display text
        #[arg(long)]
        raw: bool,
        /// Print each cell's role: input-named, constant-unnamed, computed-local, …
        #[arg(long, conflicts_with_all = ["raw", "names", "formulas"])]
        roles: bool,
        /// Print the named expression bound to each cell, where one is
        #[arg(long, conflicts_with_all = ["raw", "roles"])]
        names: bool,
        /// Print each cell's formula source rather than its value
        ///
        /// With --names as well, the formula is printed the way a formula bar reads it:
        /// display form with every reference that a name stands for spelled as that name.
        #[arg(long, conflicts_with_all = ["raw", "roles"])]
        formulas: bool,
        /// Print the lint rules each cell breaks, comma-separated, where it breaks any
        ///
        /// Every cell a finding is about, where `lint` reports a group once: each number in a
        /// column of numbers stored as text.
        #[arg(long, conflicts_with_all = ["raw", "roles", "names", "formulas"])]
        findings: bool,
    },

    /// Print the document as its projection — the plain-text form
    ///
    /// The same text a `.grind` file holds, and what each window's source view shows. Every
    /// command here also reads a `.grind` file directly.
    Project {
        file: PathBuf,
        /// Print what each stretch of the text is instead: one `kind<TAB>start<TAB>end` line per
        /// token
        ///
        /// What an editor would colour the text by.
        #[arg(long, conflicts_with = "anchors")]
        tokens: bool,
        /// Print where each cell is instead: one `address<TAB>line<TAB>start<TAB>end` line per
        /// address
        #[arg(long)]
        anchors: bool,
        /// With --anchors, for a .grind file: positions in the file as written
        ///
        /// A .grind somebody wrote has its own comments and alignment, so its lines are not the
        /// ones `project` prints. This gives each address's place in the file itself.
        #[arg(long, requires = "anchors")]
        as_read: bool,
    },

    /// Check the document for problems
    ///
    /// A cached value that disagrees with its formula, a formula naming a sheet that is gone or
    /// reading a cell that is empty, and anything a `.grind` of the document would leave out, each
    /// with its address. Nothing is written. Exits with status 4 when it finds an error; warnings
    /// and hints do not.
    Lint {
        file: PathBuf,
        /// Report the house-style hints too, which are off by default
        #[arg(long)]
        hints: bool,
        /// Silence one rule, by id; repeatable
        #[arg(long, value_name = "RULE")]
        off: Vec<String>,
        /// List the rules instead of running them
        #[arg(long)]
        rules: bool,
    },

    /// Set a cell's value or formula
    ///
    /// A leading '=' makes it a formula, in OpenFormula syntax (below), and a leading apostrophe
    /// forces text; otherwise the value is taken as a number, TRUE or FALSE, or text. "-" reads
    /// the value from stdin. `get --formula` prints a formula back as stored.
    ///
    /// Each call reads and rewrites the whole file. For many cells, `paste` writes a rectangle of
    /// tab-separated rows in one call and one undo step — hundreds of times faster than a loop
    /// of `set` — and `grind build` writes a whole document from a script.
    #[command(after_long_help = FORMULA_SYNTAX)]
    Set {
        file: PathBuf,
        /// Cell address, e.g. A1 or Data.B2
        address: String,
        /// The value, or a formula such as '=SUM([.B2:.B4])'; hyphen-leading values are taken
        /// literally, so -1 is a number
        #[arg(allow_hyphen_values = true)]
        value: String,
        /// Store the value as text, whatever it looks like
        #[arg(long, conflicts_with = "display")]
        text: bool,
        /// Read a formula as a formula bar spells it — =SUM(B2:B4), Data.A1 — and store its
        /// OpenFormula form, =SUM([.B2:.B4]); a formula that will not convert is refused
        #[arg(long)]
        display: bool,
        /// Recalculate the document in the same undo step, unless that would spoil a cell
        #[arg(long)]
        recalc: bool,
    },

    /// Fill a rectangle from tab-separated rows
    ///
    /// Each cell is read the way `set` reads its value, a formula in OpenFormula syntax (below).
    /// "-" reads the rows from stdin. With --op the pasted numbers are combined with the cells
    /// under them instead, as Paste Special does: `paste book.ods B2:B20 1.05 --op multiply`
    /// raises every price by five per cent. A formula becomes =(…)*1.05; text and empty cells
    /// are left alone. The rows repeat across a range given as the anchor.
    #[command(after_long_help = FORMULA_SYNTAX)]
    Paste {
        file: PathBuf,
        /// Where the first cell goes, e.g. B2; with --op, a range the rows repeat across
        anchor: String,
        /// Tab-separated rows, one per line, or an HTML table, whose cells are taken as the text
        /// they showed; "-" reads them from stdin
        #[arg(allow_hyphen_values = true)]
        rows: String,
        /// Turn the rows into columns before they land, as Paste Special's Transpose does
        #[arg(long)]
        transpose: bool,
        /// Add, subtract, multiply or divide the cells under the paste by the pasted numbers
        #[arg(long, value_enum)]
        op: Option<PasteOp>,
        /// Read a formula as a formula bar spells it — =SUM(B2:B4), Data.A1 — and store its
        /// OpenFormula form, =SUM([.B2:.B4]); a formula that will not convert is refused
        #[arg(long)]
        display: bool,
        /// Recalculate the document in the same undo step, unless that would spoil a cell
        #[arg(long)]
        recalc: bool,
    },

    /// Read a CSV or TSV file into the sheet
    ///
    /// The delimiter is sniffed from the file unless you name one, so a comma file, a
    /// semicolon file and a tab file all just open. Quoted fields, doubled quotes, embedded
    /// newlines, CRLF and a byte-order mark are all read; ragged rows land where they fall.
    ///
    /// Each field arrives through the same typing rule as `set`, with four exceptions that
    /// keep a file's own data: `007` stays text rather than becoming 7, `NaN` and `inf` stay
    /// text, a leading `=` stays text unless you pass --formulas, and numbers are read in
    /// --locale's convention, else the document's own, else the setting
    /// locale's, else the system's.
    ///
    /// --dates reads ISO dates and times (2026-03-15, 10:30) as dates and times, and formats
    /// the cells they land in. Only ISO: 15/03/2026 and 03/15/2026 are the same characters
    /// meaning two different days, and guessing which is how a date column gets corrupted.
    ImportCsv {
        file: PathBuf,
        /// The CSV file to read; "-" reads it from standard input
        source: String,
        /// Where the first field goes, e.g. B2 or Data.A1
        #[arg(long, default_value = "A1")]
        at: String,
        /// Field separator: comma, semicolon, tab, pipe, or a single character. Sniffed from
        /// the file when not given
        #[arg(long, value_parser = delimiter)]
        delimiter: Option<char>,
        /// The character that quotes a field
        #[arg(long, default_value_t = '"')]
        quote: char,
        /// Read numbers the way this locale writes them: 1.234,50 is a number in de-DE
        #[arg(long, value_parser = locale)]
        locale: Option<grind_sheet::locale::Locale>,
        /// Store every field as text, guessing nothing
        #[arg(long)]
        text: bool,
        /// Let a field starting with = become a formula rather than text
        #[arg(long)]
        formulas: bool,
        /// Read ISO dates and times as dates and times, formatting the cells they land in
        #[arg(long)]
        dates: bool,
        /// Drop leading and trailing whitespace from every field
        #[arg(long)]
        trim: bool,
        /// Recalculate the document in the same undo step, unless that would spoil a cell
        #[arg(long)]
        recalc: bool,
    },

    /// Write a range out as CSV or TSV
    ///
    /// What each cell *shows*, so a date leaves as a date and a percentage as a percentage;
    /// --formulas writes the formula instead, in the spelling a formula bar shows. With no
    /// range, everything the sheet uses. Writes to standard output unless --out names a file.
    ///
    /// A field is quoted only when leaving it bare would change what a reader sees — it holds
    /// the delimiter, a quote, a line break, or padding whitespace.
    ExportCsv {
        file: PathBuf,
        /// Cell range, e.g. A1:D20; everything the sheet uses when left out
        address: Option<String>,
        /// Write to this file instead of standard output
        #[arg(long, short)]
        out: Option<PathBuf>,
        /// Field separator: comma, semicolon, tab, pipe, or a single character
        #[arg(long, value_parser = delimiter, default_value = "comma")]
        delimiter: char,
        /// The character that quotes a field
        #[arg(long, default_value_t = '"')]
        quote: char,
        /// Quote every field, not only the ones that need it
        #[arg(long)]
        quote_all: bool,
        /// End every record with CRLF, as RFC 4180 asks
        #[arg(long)]
        crlf: bool,
        /// Start the file with a UTF-8 byte-order mark, which is what Excel looks for
        #[arg(long)]
        bom: bool,
        /// Write formulas where a cell has one, instead of what they computed
        #[arg(long)]
        formulas: bool,
    },

    /// Export the spreadsheet as a PDF, ready to print
    ///
    /// What the file says it prints: its print ranges or else every sheet that is not hidden, on
    /// the page style of each, with its scale, page breaks, repeated rows and columns, header and
    /// footer, and gridlines only where the page style asks for them. A page with nothing on it is
    /// left out. Formulas print the values the file holds; `grind sheet recalc` brings them up to
    /// date.
    ///
    /// A PDF/A-2b file, on A4 unless the file or `--paper` says otherwise. Paper is ISO 216 only:
    /// `a4`, `a5`, `a3-landscape`, …. The same document always writes the same bytes.
    ExportPdf {
        file: PathBuf,
        /// Where to write the PDF
        out: PathBuf,
        /// Print only this sheet, by name, even when it is hidden
        #[arg(long, value_name = "NAME")]
        sheet: Option<String>,
        /// Print on this paper instead of the document's own, e.g. a4 or a5-landscape
        #[arg(long, value_parser = paper)]
        paper: Option<grind_core::page::PageGeometry>,
        /// The PDF's title when the document states none (`grind meta --title` sets one) — the
        /// file name without its extension when neither does
        #[arg(long)]
        title: Option<String>,
        /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
        #[arg(long)]
        bundled_fonts: bool,
        /// Leave out what the document says about itself: no title, author, subject, keywords
        /// or language, and a fixed date
        #[arg(long, conflicts_with = "title")]
        without_properties: bool,
    },

    /// Replicate one cell across a rectangle — extend a calculation the way a drag handle
    /// or Ctrl+D/Ctrl+R does
    ///
    /// A formula's relative references shift by each target's offset from `source`; its
    /// absolute ones (`$`) do not move. A plain value is copied as is.
    Fill {
        file: PathBuf,
        /// The cell whose content is replicated, e.g. A1
        source: String,
        /// Where it lands, e.g. A2:A10 or B1:D1
        address: String,
        /// Recalculate the document in the same undo step, unless that would spoil a cell
        #[arg(long)]
        recalc: bool,
    },

    /// Sort a range's rows by one or more of its columns
    ///
    /// `sheet sort book.ods A1:D20 C B:desc` orders the rows by column C, rows with the same C by
    /// column B from the largest down. Numbers come before text and text before errors; empty
    /// cells come last either way. Text is ordered the way the document's locale orders it,
    /// ignoring case unless --case is given. One cell sorts the block of filled cells around it.
    /// A first row of text over rows holding numbers is taken as a heading and stays put, unless
    /// --header or --no-header says otherwise. A moved formula keeps pointing at the same places
    /// relative to its row; formulas outside the range are left as they are. A range with merged
    /// cells or a checkbox in it is refused.
    Sort {
        file: PathBuf,
        /// The rows to sort, e.g. A1:D20 or Data.A1:D20, or one cell in them
        range: String,
        /// A column to sort by, e.g. C, or C:desc for largest first; repeat for a tie-breaker. With
        /// none, the range's first column.
        keys: Vec<String>,
        /// The range's first row is a heading and stays where it is
        #[arg(long, conflicts_with = "no_header")]
        header: bool,
        /// The range's first row is sorted with the rest
        #[arg(long)]
        no_header: bool,
        /// Sort lower case before upper case, rather than treating them as the same
        #[arg(long)]
        case: bool,
    },

    /// Insert empty rows above a cell's row, moving everything below down
    ///
    /// Every reference to the rows that move, on any sheet or in a name, follows them, and a
    /// range spanning the new rows grows, as do a filter, a merge and a conditional format. A
    /// sheet with a checkbox or a chart on it, or read by one on another sheet, is refused for now.
    InsertRows {
        file: PathBuf,
        /// A cell in the row the new rows go above, e.g. A5 or Sheet2.A5
        at: String,
        /// How many rows
        #[arg(long, default_value_t = 1)]
        count: u32,
    },

    /// Delete rows, moving everything below up
    ///
    /// A reference to a deleted cell becomes #REF!, and a range losing rows shrinks.
    DeleteRows {
        file: PathBuf,
        /// A cell in the first row to delete, e.g. A5 or Sheet2.A5
        at: String,
        /// How many rows
        #[arg(long, default_value_t = 1)]
        count: u32,
    },

    /// Insert empty columns left of a cell's column, moving everything right of it
    ///
    /// The column twin of insert-rows: every reference, filter field and merge follows.
    InsertCols {
        file: PathBuf,
        /// A cell in the column the new columns go left of, e.g. C1 or Sheet2.C1
        at: String,
        /// How many columns
        #[arg(long, default_value_t = 1)]
        count: u32,
    },

    /// Delete columns, moving everything right of them left
    ///
    /// The column twin of delete-rows.
    DeleteCols {
        file: PathBuf,
        /// A cell in the first column to delete, e.g. C1 or Sheet2.C1
        at: String,
        /// How many columns
        #[arg(long, default_value_t = 1)]
        count: u32,
    },

    /// Extend a range the way dragging its fill handle does, continuing a series
    ///
    /// Each row or column of the range goes on as a series where it defines one: 1, 2 becomes
    /// 3, 4, 5; one date steps by a day; dates on the same day of each month, or on each month's
    /// last day, go on by months. Anything else is repeated, a formula's relative references
    /// shifted. New cells take the number format and style of the cells they continue.
    Extend {
        file: PathBuf,
        /// The range to continue, e.g. A1:A2
        range: String,
        /// The last cell to fill to, below, above or beside the range, e.g. A12
        to: String,
        /// Recalculate the document in the same undo step, unless that would spoil a cell
        #[arg(long)]
        recalc: bool,
    },

    /// Evaluate a formula against the document without storing anything
    ///
    /// The address is where the formula would sit, which is what its relative references
    /// are relative to, and the sheet [.A1] means. Prints the value; a formula `set` would
    /// refuse is the same error here.
    #[command(after_long_help = FORMULA_SYNTAX)]
    Eval {
        file: PathBuf,
        /// Cell address the formula would live at, e.g. B5 or Data.B5
        address: String,
        /// The formula, in OpenFormula syntax, e.g. '=SUM([.B2:.B4])'
        #[arg(allow_hyphen_values = true)]
        formula: String,
        /// Read the formula as a formula bar spells it — =SUM(B2:B4) — rather than as stored
        #[arg(long)]
        display: bool,
        /// Take the formula apart: every sub-expression on its own line, indented by depth,
        /// with what it comes to in place ("not evaluated" for a branch not taken)
        #[arg(long)]
        trace: bool,
        /// What if a cell held something else: ADDRESS=VALUE, read as typing VALUE into that
        /// cell would read it, for this evaluation only (repeatable; an empty VALUE is a blank)
        #[arg(
            long = "with",
            value_name = "ADDRESS=VALUE",
            allow_hyphen_values = true
        )]
        with: Vec<String>,
        /// Lay the formula out over several lines, nesting indented, in display syntax; with
        /// --trace, each line's answer beside it. Read-only: nothing stored is laid out
        #[arg(long)]
        pretty: bool,
        /// The width --pretty lays out to, in characters
        #[arg(long, default_value_t = 60, requires = "pretty")]
        width: usize,
    },

    /// Clear a cell or a range, leaving it empty
    Clear {
        file: PathBuf,
        /// Cell address or range, e.g. A1 or B2:D40
        address: String,
        /// Remove only the formula, keeping the value it last computed (one cell)
        #[arg(long)]
        formula_only: bool,
    },

    /// Set how a cell or range is displayed
    ///
    /// The value never changes — a number format is display only. `general` removes the
    /// format, leaving the plain spelling of the value.
    Format {
        file: PathBuf,
        /// Cell address or range, e.g. B2:B40 or Data.C:C
        address: String,
        /// How to display it
        #[arg(value_enum, required_unless_present = "show", conflicts_with = "show")]
        style: Option<Style>,
        /// Digits after the decimal point, for number, percent and currency
        #[arg(long, default_value_t = 2)]
        decimals: u8,
        /// Group thousands, e.g. 1,234,567
        #[arg(long)]
        grouping: bool,
        /// Currency symbol — written before the amount for $ and £, after it for € and the rest
        #[arg(long, default_value = grind_sheet::numfmt::DEFAULT_CURRENCY)]
        symbol: String,
        /// Locale for the decimal and grouping characters, e.g. de-DE. Defaults to the
        /// document's own (`sheet locale`), then the setting locale, then the system's
        /// (LANG), then none.
        #[arg(long, value_parser = locale)]
        locale: Option<grind_sheet::locale::Locale>,
        /// Print the format of one cell instead of setting one
        #[arg(long, conflicts_with_all = ["decimals", "grouping", "symbol", "locale"])]
        show: bool,
    },

    /// Copy one range's look onto another: cell style and number format, values untouched
    ///
    /// `sheet clone-format book.ods A1:B1 A3:D20` gives A3:D20 the bold, colours, borders,
    /// alignment and number formats of A1:B1, the source repeated across a larger target; a
    /// one-cell target (D5, Data.D5) takes the source's size from there. What every window's
    /// Clone Formatting and Paste Formatting do. One undo step.
    CloneFormat {
        file: PathBuf,
        /// The range whose look is copied, e.g. A1:B1 or Data.A1
        source: String,
        /// Where it goes, e.g. A3:D20, or one cell to start from
        target: String,
    },

    /// Set how a cell or range looks
    ///
    /// Replaces the cell's styling rather than adding to it, so `sheet style A1` with no options
    /// makes A1 plain again; use --show first to read the current styling. The font family cannot
    /// be set.
    Style {
        file: PathBuf,
        /// Cell address or range, e.g. A1:D1 or Data.B:B
        address: String,
        /// Print the styling of one cell instead of setting any
        #[arg(long, conflicts_with_all = [
            "bold", "italic", "underline", "strike", "color", "background", "align", "valign",
            "wrap", "size", "border", "indent", "rotate",
        ])]
        show: bool,
        #[arg(long)]
        bold: bool,
        #[arg(long)]
        italic: bool,
        /// Underline the text
        #[arg(long)]
        underline: bool,
        /// Strike the text through
        #[arg(long)]
        strike: bool,
        /// Text colour: a palette name (navy, red, silver, …) or #rrggbb
        #[arg(long, value_parser = style::color)]
        color: Option<String>,
        /// Cell background: a palette name, #rrggbb, or "transparent"
        #[arg(long, value_parser = style::color)]
        background: Option<String>,
        /// Horizontal alignment
        #[arg(long, value_enum)]
        align: Option<Align>,
        /// Vertical alignment
        #[arg(long, value_enum)]
        valign: Option<VAlign>,
        /// Wrap text at the cell edge
        #[arg(long)]
        wrap: bool,
        /// Font size, e.g. 14pt
        #[arg(long)]
        size: Option<String>,
        /// Border on every edge, as width, line and colour: "0.5pt solid navy"
        #[arg(long, value_parser = style::border)]
        border: Option<String>,
        /// Indent the text from the cell's left edge: an ODF length, e.g. 0.5cm
        #[arg(long)]
        indent: Option<String>,
        /// Turn the text anticlockwise by this many degrees, e.g. 45 or 90
        #[arg(long)]
        rotate: Option<String>,
    },

    /// Set the width of a column or a run of columns
    ///
    /// With no length, prints the width of every column in the range that has one of its own —
    /// nothing when all are at the default.
    Width {
        file: PathBuf,
        /// A column or a run of them: B, B:D, or Data.B:D
        columns: String,
        /// An ODF length: 2.5cm, 64pt, 0.9in. Omit to print.
        length: Option<String>,
        /// Back to the default width
        #[arg(long, conflicts_with = "length")]
        clear: bool,
    },

    /// Set the height of a row or a run of rows
    ///
    /// Like `width`, addressed by row number: 3, 3:7, or Data.3:7.
    Height {
        file: PathBuf,
        /// A row or a run of them: 3, 3:7, or Data.3:7
        rows: String,
        /// An ODF length: 0.5cm, 14pt. Omit to print.
        length: Option<String>,
        /// Back to the default height
        #[arg(long, conflicts_with = "length")]
        clear: bool,
    },

    /// Fit columns to what they hold, and rows to their text
    ///
    /// `sheet fit book.ods B:D` makes each column wide enough for what it has to hold: every
    /// number, and the labels a cell beside them would cut. A label free to run on into an empty
    /// cell asks for nothing; one far longer than the others in its column is cut, or wraps if its
    /// cell wraps; the first (its header) is cut only past five default columns. A title running
    /// on over cells that share its fill widens them until they hold it. A column that shows
    /// nothing keeps its width. `sheet fit book.ods 3:7` removes those rows' fixed heights, so each
    /// grows to hold what is in it. With no columns or rows named, fits every sheet whole — every
    /// column in use, and every row whose height cuts its wrapped text or leaves two lines spare —
    /// like the windows' Fit Content to Cells. One undo step per sheet. Text is measured in the
    /// Liberation fonts grind ships, which match the widths of the usual spreadsheet fonts.
    Fit {
        file: PathBuf,
        /// A column or a run of them (B, B:D, Data.B:D), or a row or a run (3, 3:7, Data.3:7)
        tracks: Option<String>,
    },

    /// Hide — or with --unhide, show — a column or a row, or a run of them
    ///
    /// `sheet hide book.ods B:D` hides columns B through D; `sheet hide book.ods 3:7` hides rows 3
    /// through 7. With nothing named, prints every column and row hidden by hand, on every sheet.
    Hide {
        file: PathBuf,
        /// A column or a run of them (B, B:D, Data.B:D), or a row or a run (3, 3:7, Data.3:7)
        tracks: Option<String>,
        /// Show it again instead of hiding it
        #[arg(long)]
        unhide: bool,
    },

    /// Freeze the rows above a cell and the columns left of it, so they stay put while the rest
    /// scrolls
    ///
    /// `sheet freeze book.ods B2` keeps row 1 and column A in place; `A2` only the first row, `B1`
    /// only the first column, and `A1` freezes nothing. `Data.B2` freezes another sheet. With no
    /// cell, prints each frozen sheet and the cell it is frozen at.
    Freeze {
        file: PathBuf,
        /// The first cell that scrolls (B2, Data.B2)
        at: Option<String>,
    },

    /// Print only these ranges of a sheet, each on pages of its own — or with --clear, all of it
    ///
    /// `sheet print-range book.ods A1:F40` leaves everything outside it off the paper; `A:F` takes
    /// whole columns, however long they grow, and `Data.A1:F40` is another sheet's. Several ranges
    /// print one after the other, and replace the ones the sheet had. With no range, prints each
    /// sheet's.
    PrintRange {
        file: PathBuf,
        /// What prints: A1:F40, A:F, Data.A1:F40
        ranges: Vec<String>,
        /// Print the whole of this sheet again
        #[arg(long, value_name = "SHEET", conflicts_with = "ranges")]
        clear: Option<String>,
    },

    /// Print a run of rows or columns again on every page — or with --clear, on the first only
    ///
    /// `sheet print-repeat book.ods 1` puts the heading row at the top of every page, and `A:B` the
    /// first two columns at its left; `Data.1:2` is another sheet's. A sheet repeats one run of
    /// each. With nothing named, prints what every sheet repeats.
    PrintRepeat {
        file: PathBuf,
        /// A row or a run of them (1, 1:2, Data.1:2), or a column or a run (A, A:B)
        tracks: Option<String>,
        /// Repeat no row and no column of this sheet
        #[arg(long, value_name = "SHEET", conflicts_with = "tracks")]
        clear: Option<String>,
    },

    /// Hide a sheet, so it has no tab — or with --unhide, show it again
    ///
    /// Formulas still use a hidden sheet's cells. The last sheet shown cannot be hidden. With no
    /// sheet named, prints the hidden ones.
    HideSheet {
        file: PathBuf,
        /// The sheet, by name
        sheet: Option<String>,
        /// Show it again instead of hiding it
        #[arg(long)]
        unhide: bool,
    },

    /// Merge a range into one cell — or with `--unmerge`, take every merge in it away
    ///
    /// `sheet merge book.ods B2:D2` draws B2's value across B2 to D2; whatever C2 and D2 held
    /// stays, out of sight, and comes back on unmerge. A merge it overlaps is replaced. With no
    /// range, prints every merged range, across every sheet.
    Merge {
        file: PathBuf,
        /// A range: B2:D2, or Data.A4:A6
        range: Option<String>,
        /// Take away every merge the range overlaps instead
        #[arg(long)]
        unmerge: bool,
    },

    /// Put a checkbox in a cell, linked to the cell whose TRUE or FALSE it shows and sets —
    /// or tick it, or take it away
    ///
    /// `sheet checkbox book.ods B5 --link E5` draws a checkbox in B5 that is ticked while E5 is
    /// TRUE; `--toggle` ticks or unticks it, which writes E5. With no cell, prints every
    /// checkbox, across every sheet.
    Checkbox {
        file: PathBuf,
        /// The cell it is drawn in: B5, or Data.B5
        cell: Option<String>,
        /// The cell it is linked to: E5, or Data.E5. Without one, it holds its own state
        #[arg(long, conflicts_with_all = ["remove", "toggle"])]
        link: Option<String>,
        /// The text drawn beside the box
        #[arg(long, conflicts_with_all = ["remove", "toggle"])]
        label: Option<String>,
        /// Tick it if it is not ticked, untick it if it is
        #[arg(long, conflicts_with = "remove")]
        toggle: bool,
        /// Take it away
        #[arg(long)]
        remove: bool,
    },

    /// Put a comment on a cell, read it, or take it away
    ///
    /// `sheet comment book.ods B5 "Check with Ana"` puts one on B5, or gives the one there
    /// another text and keeps its author and date. An author or a date is only written when
    /// `--author` or `--date` says it. With a cell alone, prints its comment; with no cell,
    /// every comment, across every sheet.
    Comment {
        file: PathBuf,
        /// The cell it is on: B5, or Data.B5
        cell: Option<String>,
        /// What it says; a line break starts a new paragraph
        text: Option<String>,
        /// Who wrote it; an empty name takes the author away
        #[arg(long, requires = "cell")]
        author: Option<String>,
        /// When, as 2026-03-04T09:30:00; an empty one takes the date away
        #[arg(long, requires = "cell")]
        date: Option<String>,
        /// Keep it open on the sheet
        #[arg(long, requires = "cell", conflicts_with = "hide")]
        show: bool,
        /// Show it only when its cell is pointed at
        #[arg(long, requires = "cell")]
        hide: bool,
        /// Take it away
        #[arg(long, requires = "cell", conflicts_with_all = ["text", "author", "date", "show", "hide"])]
        remove: bool,
    },

    /// Make a cell's text a link, read where it goes, or make it plain text again
    ///
    /// `sheet link book.ods B5 https://example.org/` links the whole text of B5; an empty cell
    /// says the address, or what `--text` gives it. `#Data.B2` goes to a cell of the document.
    /// Only text can be a link, not a number or a formula. With a cell alone, prints its links;
    /// with no cell, every link, across every sheet. Nothing is opened or fetched.
    Link {
        file: PathBuf,
        /// The cell: B5, or Data.B5
        cell: Option<String>,
        /// Where it goes: an address, or `#` and a cell, a sheet or a name of the document
        address: Option<String>,
        /// What the cell says
        #[arg(long, requires = "address")]
        text: Option<String>,
        /// Make it plain text again
        #[arg(long, requires = "cell", conflicts_with_all = ["address", "text"])]
        remove: bool,
    },

    /// Draw a range differently while a formula is true — a conditional-format rule — or list
    /// or take away a sheet's rules
    ///
    /// `sheet rule book.ods B5:D9 '[.$E5]=TRUE()' --background green` fills B5:D9's rows green
    /// wherever column E is TRUE: the condition is ODF syntax, written from the range's top-left
    /// cell, and moved to every other cell the way a fill moves a formula. A new rule goes
    /// after every rule the sheet has, and the first that holds at a cell is the one drawn.
    /// `--remove 2` takes the sheet's second rule away; `--clear` every rule that touches the
    /// range. With no condition, prints every rule, across every sheet, numbered per sheet.
    Rule {
        file: PathBuf,
        /// A range: B5:D9, or Data.B5:D9 — or with `--remove`, a sheet name
        range: Option<String>,
        /// The condition, in ODF syntax: '[.$E5]=TRUE()' (a leading = is allowed)
        condition: Option<String>,
        /// Take the rule with this number (as listed) off the range's sheet
        #[arg(long, conflicts_with_all = ["condition", "clear"])]
        remove: Option<usize>,
        /// Take away every rule on the range's sheet that touches the range
        #[arg(long, conflicts_with = "condition")]
        clear: bool,
        #[arg(long)]
        bold: bool,
        #[arg(long)]
        italic: bool,
        /// Underline the text
        #[arg(long)]
        underline: bool,
        /// Strike the text through
        #[arg(long)]
        strike: bool,
        /// Text colour: a palette name (navy, red, silver, …) or #rrggbb
        #[arg(long, value_parser = style::color)]
        color: Option<String>,
        /// Cell background: a palette name, #rrggbb, or "transparent"
        #[arg(long, value_parser = style::color)]
        background: Option<String>,
        /// Font size, e.g. 14pt
        #[arg(long)]
        size: Option<String>,
        /// Border on every edge, as width, line and colour: "0.5pt solid navy"
        #[arg(long, value_parser = style::border)]
        border: Option<String>,
    },

    /// Say what may be typed into cells, or list or take away what was said
    ///
    /// `sheet validate book.ods B2:B20 --list red green` offers a list and refuses anything else;
    /// `--from D1:D9` takes the list from cells or a name. `--whole 1..100`, `--date '>=2026-01-01'`
    /// and the others take a test: `1..5`, `not 1..5`, `>=18`, `<0`, `!=7`, each value a number, a
    /// date, a time or a formula in ODF syntax written from the range's top-left cell. What the
    /// cells hold already stays, and only what is typed is asked: a paste goes in as it is. A range
    /// takes its cells from the rules they had. With a range alone, prints the rules on it; with
    /// none, every rule, across every sheet.
    Validate {
        file: PathBuf,
        /// A range: B2:B20, B:B, or Data.B2:B20
        range: Option<String>,
        #[command(flatten)]
        accepts: Box<ValidateAccepts>,
        /// What to say to anything else, in place of a sentence that says what is accepted
        #[arg(long, value_name = "TEXT", requires = "accepts")]
        error: Option<String>,
        /// The title of that
        #[arg(long, value_name = "TEXT", requires = "accepts")]
        error_title: Option<String>,
        /// Let anything in, and only say so
        #[arg(long, requires = "accepts")]
        warn: bool,
        /// What to say while such a cell is selected
        #[arg(long, value_name = "TEXT", requires = "accepts")]
        help_text: Option<String>,
        /// The title of that
        #[arg(long, value_name = "TEXT", requires = "accepts")]
        help_title: Option<String>,
        /// Have LibreOffice's Mark Invalid Data count an empty cell too
        #[arg(long, requires = "accepts")]
        no_empty: bool,
        /// Offer the list in alphabetical order
        #[arg(long, requires = "accepts", conflicts_with = "no_dropdown")]
        sorted: bool,
        /// Do not offer the list; it still says what is accepted
        #[arg(long, requires = "accepts")]
        no_dropdown: bool,
        /// Let the range hold anything again
        #[arg(long, requires = "range", conflicts_with = "accepts")]
        clear: bool,
    },

    /// Move a number out of a formula into a named input cell
    ///
    /// The number goes into --to, which must be empty and on the same sheet; --name names that
    /// cell, and the formula reads the name instead of the number. Refused when that would
    /// change what the formula computes. One undo step.
    Extract {
        file: PathBuf,
        /// The cell whose formula holds the number
        cell: String,
        /// The number as the formula writes it, e.g. 0.19 or 5%
        number: String,
        /// The empty cell the number moves to
        #[arg(long)]
        to: String,
        /// What to call it
        #[arg(long)]
        name: String,
        /// Which occurrence, counting from 1, when the formula has the number more than once
        #[arg(long)]
        nth: Option<usize>,
    },

    /// Define, redefine, rename, inline or delete a named range or expression
    ///
    /// With no target, prints what the name stands for. `sheet info` lists them all.
    Name {
        file: PathBuf,
        /// The name, as a formula would spell it: a letter or _, then letters, digits or _
        name: String,
        /// An address (`Data.B2:C9`), or an expression when it starts with `=`
        /// (`=SUM([$Data.$B$2:.$B$9])`). Omit to print the current definition.
        target: Option<String>,
        /// Delete the name instead
        #[arg(long, conflicts_with = "target")]
        delete: bool,
        /// Rename it, and every formula and every other name that uses it — one undo step
        #[arg(long, value_name = "NEW", conflicts_with_all = ["target", "delete"])]
        rename: Option<String>,
        /// Write what it stands for into every formula and name that uses it, then delete it —
        /// one undo step
        #[arg(long, conflicts_with_all = ["target", "delete", "rename"])]
        inline: bool,
    },

    /// Filter rows by a set of values per column
    ///
    /// `sheet filter book.ods A1:F12 C=Desk C=Lamp` keeps the rows whose column C holds one of
    /// those values and hides the rest. A value is matched exactly against what the cell displays;
    /// `C=` keeps the empty ones. With no range, prints each sheet's filter and the rows it hides.
    Filter {
        file: PathBuf,
        /// The filtered range, header row included: A1:F12, or Data.A1:F12. With --clear,
        /// any address on the sheet whose filter is to go.
        range: Option<String>,
        /// A column and one value it keeps: C=Desk. Repeat for more values or more columns.
        keep: Vec<String>,
        /// Remove the filter instead
        #[arg(long)]
        clear: bool,
        /// The range's first row is data rather than a heading
        #[arg(long)]
        no_header: bool,
    },

    /// Format a range as a table: autofilter, alternating row shading, an optional totals row, and
    /// a named range, in one undo step
    ///
    /// `sheet format-table book.ods A1:D12` bands the range, adds filter buttons on row 1, and
    /// names it `Table1` (or the next unused `TableN`), printing the name. The result is an
    /// ordinary filter, styling and name, so there is no un-format: `sheet filter --clear`, `sheet
    /// style` and `sheet name --delete` undo the parts, or undo the step.
    FormatTable {
        file: PathBuf,
        /// The table's range, header row included: A1:D12, or Data.A1:D12
        range: String,
        /// The range's first row is data rather than a heading
        #[arg(long)]
        no_header: bool,
        /// Append a totals row: the aggregate under every column it can answer for, its own
        /// word in the first. Bare --totals is a sum; name one of sum, average, count,
        /// count-numbers, min, max, stdev, var for the rest
        #[arg(long, num_args = 0..=1, default_missing_value = "sum")]
        totals: Option<grind_sheet::TotalsFunction>,
        /// The named range to create; default is the next unused Table1, Table2, …
        #[arg(long)]
        name: Option<String>,
    },

    /// Append an empty sheet
    Add {
        file: PathBuf,
        /// The new sheet's name, unique in the document; default is the first unused Sheet1,
        /// Sheet2, … — what every window's Add Sheet calls it
        name: Option<String>,
    },

    /// Rename a sheet
    ///
    /// Every formula, named expression and chart range naming the old sheet follows it, in
    /// one undo step. `sheet info` lists the sheets.
    Rename {
        file: PathBuf,
        /// The sheet to rename
        sheet: String,
        /// Its new name
        name: String,
    },

    /// Move a sheet to another place among the tabs
    ///
    /// `sheet move book.ods Data 1` makes Data the first sheet. Formulas name sheets, so none
    /// changes; a range across sheets covers whichever sheets lie between its ends afterwards.
    Move {
        file: PathBuf,
        /// The sheet to move
        sheet: String,
        /// Where it goes, counting the first sheet as 1
        position: usize,
    },

    /// Delete a sheet and everything on it
    ///
    /// The document's last sheet cannot be deleted. Undo brings the cells back.
    Remove {
        file: PathBuf,
        /// The sheet to delete
        sheet: String,
    },

    /// Recalculate every formula in the document
    Recalc { file: PathBuf },

    /// Undo the last change recorded in the session
    Undo { file: PathBuf },

    /// Redo the last undone change recorded in the session
    Redo { file: PathBuf },

    /// Parse a formula and print it back in normalised form
    ///
    /// Stored form brackets its references — =SUM([.B2:.B4]) — and display form, what a
    /// formula bar shows, does not: =SUM(B2:B4). The two convert losslessly, so
    /// --from-display turns a formula written the familiar way into one `set` takes.
    #[command(after_long_help = FORMULA_SYNTAX)]
    Fmt {
        /// The formula, e.g. '=SUM([.A1:.A2])'
        #[arg(allow_hyphen_values = true)]
        formula: String,
        /// Print it in display form, without the brackets
        #[arg(long, conflicts_with_all = ["from_display", "friendly"])]
        display: bool,
        /// Read display form and print the stored form
        #[arg(long, conflicts_with = "friendly")]
        from_display: bool,
        /// Print it for reading: full function names, one argument per line once it is too wide,
        /// each argument labelled with its parameter. For reading only; it cannot be typed back in
        #[arg(long)]
        friendly: bool,
        /// With --friendly, keep it on one line however wide it gets — what a formula bar
        /// shows, as against the multi-line explanation
        #[arg(long, requires = "friendly")]
        inline: bool,
    },

    /// Print every misspelt word in a text cell, with its cell and where in it the word starts
    ///
    /// Only typed text is checked — never a number, a date or a formula's result. A word any of
    /// the dictionaries knows is accepted, unless --language names one, which is then the only one
    /// checked. Suggestions come from the language the document states, else the one whose
    /// dictionary knows most of its words, which is printed to stderr. Words in your personal
    /// dictionary ($XDG_CONFIG_HOME/grind/words) are accepted; --add puts one there. Nothing is
    /// written to the document.
    Spell {
        #[arg(required_unless_present = "add")]
        file: Option<PathBuf>,
        /// Cells to check, e.g. B2:D9 or Sheet2.A1 — on every sheet checked when unqualified,
        /// everywhere when left out
        range: Option<String>,
        /// Check only this sheet, by name
        #[arg(long, value_name = "NAME")]
        sheet: Option<String>,
        /// The language to check in: en, de, fr, es, it, pt or pl, or any tag of one (de-AT,
        /// en_GB.UTF-8)
        #[arg(long, value_name = "LANG")]
        language: Option<String>,
        /// Print what each word might have been, best first
        #[arg(long)]
        suggest: bool,
        /// Add a word to your own list instead of checking anything
        #[arg(long, value_name = "WORD", conflicts_with_all = ["range", "sheet", "language", "suggest"])]
        add: Option<String>,
    },

    /// Replace one misspelt word in a text cell — what picking a suggestion does
    ///
    /// The word is named as well as placed, so a correction aimed at a cell that has since
    /// changed is refused rather than overwriting whatever is there now. The cell stays text
    /// and keeps its look; one undo step.
    Correct {
        file: PathBuf,
        /// The cell, e.g. B4 or Sheet2.B4
        address: String,
        /// The word that is there now
        word: String,
        /// What it should be
        with: String,
        /// Where the word starts, in characters, as `sheet spell` prints it — the first time
        /// the word occurs in the cell when left out
        #[arg(long, value_name = "N")]
        at: Option<usize>,
    },

    /// Print every cell holding some text, with its address
    ///
    /// What is searched is what a formula bar shows: a formula in display syntax
    /// (=SUM(B2:B4)), a date in ISO, a number in the document's own spelling. Case is ignored
    /// unless --match-case says otherwise.
    Find {
        file: PathBuf,
        #[arg(allow_hyphen_values = true)]
        needle: String,
        #[command(flatten)]
        search: SearchArgs,
    },

    /// Replace some text in every cell holding it, as one undo step
    ///
    /// Each changed cell is re-read as if the replaced text had been typed into it, so a
    /// formula stays a formula and a number stays a number. A formula the replace would
    /// break is left alone and named on stderr; the rest is still replaced.
    Replace {
        file: PathBuf,
        #[arg(allow_hyphen_values = true)]
        needle: String,
        #[arg(allow_hyphen_values = true)]
        replacement: String,
        #[command(flatten)]
        search: SearchArgs,
        /// Recalculate the document in the same undo step, unless that would spoil a cell
        #[arg(long)]
        recalc: bool,
    },

    /// List every calculated cell in a document — its formula, its result, what it calls
    ///
    /// Plain arithmetic counts: =A1/2 calls no function and is still a calculation.
    Calculations {
        file: PathBuf,
        /// Only cells whose sheet, address, formula or function names contain this
        #[arg(long, value_name = "TEXT")]
        filter: Option<String>,
    },

    /// List the OpenFormula functions grind implements
    ///
    /// One name per line, spelled as a formula calls it; how many of the standard's core set
    /// that is goes to standard error. A name not listed reads #NAME? in a formula.
    ///
    /// --long prints five tab-separated fields per function: the call as the standard writes
    /// it, the same call with readable parameter names, the category, a one-line summary, and
    /// the section of the standard that defines it. --format json gives every function as an
    /// object with those fields (name, syntax, call, category, summary, section), --long or not.
    ///
    /// Reading the syntax: each parameter is a type, then a name. `[ … ]` is optional,
    /// `[ … ]...` may repeat, `{ … } +` is one or more; `A|B` takes either. Number, Integer,
    /// Text and Logical are values, which may be a cell; Reference is a cell or range and
    /// cannot be a constant; NumberSequence and NumberSequenceList take numbers, ranges or
    /// both; Criterion is a value or text such as ">=10"; DateParam is a date. Arguments are
    /// separated by `;`, so
    ///
    ///   SUMIFS( Reference R ; Reference R1 ; Criterion C1 [ ; Reference R2 ; Criterion C2 ]... )
    ///
    /// is called as =SUMIFS([.C2:.C9];[.A2:.A9];"east";[.B2:.B9];">100").
    #[command(after_long_help = FORMULA_SYNTAX)]
    Functions {
        /// Print each one's syntax, a readable call, its category, summary and section
        #[arg(long)]
        long: bool,
        /// Only functions whose name contains this
        #[arg(long, value_name = "TEXT")]
        filter: Option<String>,
    },

    /// Add a chart — bar, line, pie or area
    ///
    /// `sheet chart-add book.ods --from A1:C5` charts a table the way the windows' Insert Chart
    /// does: a first row of text names the series, a first column of text, dates or a counting
    /// sequence names the categories, and the series run down the columns unless the figures are
    /// wider than they are tall. Any flag below overrides what that reading gave.
    ///
    /// Or spell it out: `sheet chart-add book.ods --type bar --categories B3:B9 --series C3:C9`
    /// adds a bar chart of column C, labelled by column B. Repeat --series for more than one
    /// series (a pie draws the first); each may carry its own name as `range=label-range`, e.g.
    /// `C3:C9=C2:C2`.
    ChartAdd {
        file: PathBuf,
        /// A table to chart, read the way Insert Chart reads one; `--series` is then optional
        #[arg(long, value_name = "RANGE")]
        from: Option<String>,
        /// Bar, line, pie or area; with `--from`, defaults to what the table suggests
        #[arg(value_enum, long)]
        r#type: Option<ChartType>,
        /// The range naming each category (the x axis), e.g. B3:B9
        #[arg(long)]
        categories: Option<String>,
        /// A series' values, optionally followed by `=label-range` — repeat for more than
        /// one series. Required unless `--from` is given; given, these replace its series
        #[arg(long = "series", value_name = "RANGE[=LABEL]")]
        series: Vec<String>,
        /// Which way a pie runs from twelve o'clock (default true)
        #[arg(long, value_name = "BOOL")]
        clockwise: Option<bool>,
        /// Draw the categories from the right, the last one on the left; with `--from`, true
        /// when the table lists its dates newest first
        #[arg(long, value_name = "BOOL")]
        reversed: Option<bool>,
        /// The chart's own title; with `--from`, a single series' name is the default
        #[arg(long, value_name = "TEXT")]
        title: Option<String>,
        /// Where the legend sits, or none; defaults to the end when there is more than one
        /// series to tell apart, or a pie's slices
        #[arg(value_enum, long)]
        legend: Option<LegendArg>,
        /// Which sheet the ranges (and the chart itself) are on; defaults to the first
        #[arg(long)]
        sheet: Option<String>,
        #[arg(long, default_value = "1cm")]
        x: String,
        #[arg(long, default_value = "1cm")]
        y: String,
        #[arg(long, default_value = "10cm")]
        width: String,
        #[arg(long, default_value = "8cm")]
        height: String,
        /// The x axis' own title
        #[arg(long, value_name = "TEXT")]
        x_axis_label: Option<String>,
        /// The y axis' own title
        #[arg(long, value_name = "TEXT")]
        y_axis_label: Option<String>,
        /// Draw the category names along the x axis (default true)
        #[arg(long, value_name = "BOOL")]
        x_tick_labels: Option<bool>,
        /// Draw the value scale along the y axis (default true)
        #[arg(long, value_name = "BOOL")]
        y_tick_labels: Option<bool>,
        /// Rule gridlines up from the x axis (default false)
        #[arg(long, value_name = "BOOL")]
        x_gridlines: Option<bool>,
        /// Rule gridlines across from the y axis (default false)
        #[arg(long, value_name = "BOOL")]
        y_gridlines: Option<bool>,
        /// Start the y axis at this value; `auto` leaves it to the data
        #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
        y_min: Option<ScaleEnd>,
        /// End the y axis at this value; `auto` leaves it to the data
        #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
        y_max: Option<ScaleEnd>,
        /// Count the y axis in powers of ten (default false)
        #[arg(long, value_name = "BOOL")]
        y_log: Option<bool>,
    },

    /// Change what a chart is: its type, its ranges and its axes
    ///
    /// Every flag left off keeps what the chart already has, so
    /// `sheet chart-edit book.ods 0 --type line` changes only the shape. `--series` replaces
    /// the whole list when given at all (repeat it, `RANGE[=LABEL]` each, exactly as
    /// `chart-add` takes them); a colour picked by hand survives for a series still pointing
    /// at the same range. `--categories ''` clears the categories, and the chart keeps its
    /// position and size — that is `chart-reshape`'s.
    ChartEdit {
        file: PathBuf,
        /// The chart's position in `chart-list`, 0-based
        index: usize,
        /// Defaults to the first
        #[arg(long)]
        sheet: Option<String>,
        #[arg(value_enum, long)]
        r#type: Option<ChartType>,
        /// The range naming each category (the x axis); pass an empty string to clear it
        #[arg(long)]
        categories: Option<String>,
        /// A series' values, optionally followed by `=label-range` — repeat for more than
        /// one series. Given at all, these replace every series the chart had.
        #[arg(long = "series", value_name = "RANGE[=LABEL]")]
        series: Vec<String>,
        /// Which way a pie runs from twelve o'clock
        #[arg(long, value_name = "BOOL")]
        clockwise: Option<bool>,
        /// Draw the categories from the right, the last one on the left
        #[arg(long, value_name = "BOOL")]
        reversed: Option<bool>,
        /// The chart's own title; pass an empty string to clear it
        #[arg(long, value_name = "TEXT")]
        title: Option<String>,
        /// Where the legend sits, or none
        #[arg(value_enum, long)]
        legend: Option<LegendArg>,
        /// The x axis' own title; pass an empty string to clear it
        #[arg(long, value_name = "TEXT")]
        x_axis_label: Option<String>,
        /// The y axis' own title; pass an empty string to clear it
        #[arg(long, value_name = "TEXT")]
        y_axis_label: Option<String>,
        /// Draw the category names along the x axis
        #[arg(long, value_name = "BOOL")]
        x_tick_labels: Option<bool>,
        /// Draw the value scale along the y axis
        #[arg(long, value_name = "BOOL")]
        y_tick_labels: Option<bool>,
        /// Rule gridlines up from the x axis
        #[arg(long, value_name = "BOOL")]
        x_gridlines: Option<bool>,
        /// Rule gridlines across from the y axis
        #[arg(long, value_name = "BOOL")]
        y_gridlines: Option<bool>,
        /// Start the y axis at this value; `auto` leaves it to the data
        #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
        y_min: Option<ScaleEnd>,
        /// End the y axis at this value; `auto` leaves it to the data
        #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
        y_max: Option<ScaleEnd>,
        /// Count the y axis in powers of ten
        #[arg(long, value_name = "BOOL")]
        y_log: Option<bool>,
    },

    /// List a sheet's charts
    ChartList {
        file: PathBuf,
        /// Defaults to the first
        sheet: Option<String>,
    },

    /// Say what a range or a chart is, what is true of it and what can be done with it
    ///
    /// What a window's details pane or inspector shows for a selection: its size, what its
    /// numbers add up to, how many formulas it holds, which of bold, italic, underline,
    /// strikethrough, wrap and the alignments are on, off or mixed, and the verbs that apply,
    /// most likely first. A range of whole columns is A:C, of whole rows 3:5.
    Inspect {
        file: PathBuf,
        /// A cell or a range: B2, B2:D9, A:C, 3:5 or Data.B2:D9
        #[arg(required_unless_present = "chart")]
        range: Option<String>,
        /// Inspect the chart at this position in `chart-list` instead, 0-based
        #[arg(long, conflicts_with = "range")]
        chart: Option<usize>,
        /// The chart's sheet; defaults to the first
        #[arg(long, requires = "chart")]
        sheet: Option<String>,
    },

    /// List what a cell reads and what reads it
    ///
    /// Two trees, each entry with what it shows. A range is one entry, and opens to the formulas
    /// in it. A cycle is marked where it closes. The answer says when it may be missing cells:
    /// OFFSET and INDIRECT read cells only calculating them knows.
    Dependencies {
        file: PathBuf,
        /// One cell: B2 or Data.B2
        cell: String,
        /// How many levels of each tree to list
        #[arg(long, default_value_t = 1)]
        depth: usize,
    },

    /// Remove a chart
    ChartRemove {
        file: PathBuf,
        /// The chart's position in `chart-list`, 0-based
        index: usize,
        /// Defaults to the first
        sheet: Option<String>,
    },

    /// Save a chart as a picture, SVG or PNG
    ///
    /// The ending of OUT says which: `chart.svg` keeps the text as text, `chart.png` is twice the
    /// chart's size on the sheet. Always on white, in the bundled fonts.
    ChartExport {
        file: PathBuf,
        /// The chart's position in `chart-list`, 0-based
        index: usize,
        /// Where to write it: a name ending in .svg or .png
        out: PathBuf,
        /// Defaults to the first
        #[arg(long)]
        sheet: Option<String>,
    },

    /// Move or resize a chart
    ChartReshape {
        file: PathBuf,
        /// The chart's position in `chart-list`, 0-based
        index: usize,
        #[arg(long)]
        x: String,
        #[arg(long)]
        y: String,
        #[arg(long)]
        width: String,
        #[arg(long)]
        height: String,
        /// Defaults to the first
        #[arg(long)]
        sheet: Option<String>,
    },

    /// Set a chart's axes or a mark's colour
    ///
    /// `sheet chart-style book.ods 0 --x-axis-label Party --y-axis-label Votes` titles a
    /// chart's axes, and `--y-gridlines true` rules gridlines across it.
    /// `--series-color 0=navy` sets a whole bar or line series' colour, and `--point-color
    /// 0.2=red` one bar of it or one slice of a pie — the third of series 0. Either repeatable
    /// flag with nothing after `=` — `--series-color 0=` — goes back to the default cycle.
    ChartStyle {
        file: PathBuf,
        /// The chart's position in `chart-list`, 0-based
        index: usize,
        /// Defaults to the first
        #[arg(long)]
        sheet: Option<String>,
        /// The x axis' own title; pass an empty string to clear it
        #[arg(long, value_name = "TEXT")]
        x_axis_label: Option<String>,
        /// The y axis' own title; pass an empty string to clear it
        #[arg(long, value_name = "TEXT")]
        y_axis_label: Option<String>,
        /// Draw the category names along the x axis
        #[arg(long, value_name = "BOOL")]
        x_tick_labels: Option<bool>,
        /// Draw the value scale along the y axis
        #[arg(long, value_name = "BOOL")]
        y_tick_labels: Option<bool>,
        /// Rule gridlines up from the x axis
        #[arg(long, value_name = "BOOL")]
        x_gridlines: Option<bool>,
        /// Rule gridlines across from the y axis
        #[arg(long, value_name = "BOOL")]
        y_gridlines: Option<bool>,
        /// Start the y axis at this value; `auto` leaves it to the data
        #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
        y_min: Option<ScaleEnd>,
        /// End the y axis at this value; `auto` leaves it to the data
        #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
        y_max: Option<ScaleEnd>,
        /// Count the y axis in powers of ten
        #[arg(long, value_name = "BOOL")]
        y_log: Option<bool>,
        /// A bar or line series' whole colour, as `SERIES=COLOR` (a palette name or
        /// `#rrggbb`) — `SERIES=` clears it. Repeat for more than one series.
        #[arg(long = "series-color", value_name = "SERIES=COLOR")]
        series_color: Vec<String>,
        /// One bar's or slice's colour, as `SERIES.POINT=COLOR` — `SERIES.POINT=` clears it.
        /// Repeat for more than one.
        #[arg(long = "point-color", value_name = "SERIES.POINT=COLOR")]
        point_color: Vec<String>,
    },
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
