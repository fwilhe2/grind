// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// A UI-free test of the browser boundary.
//
// It drives the real wasm module against the real `index.html`, so a failure here
// is a wasm, glue or wiring problem, and a page that misbehaves after this passes
// is CSS. The interesting one is `opening a document works with no filesystem`:
// that is rule 5 (doc/plan.md) checked end to end — bytes in through the File API,
// `App::open_bytes`, and a value out of the grid.
//
// jsdom has no layout engine — every rectangle it reports is zero — so the shell
// falls back to its metric guards and the viewport is one cell. That is enough to
// exercise everything except how things look. It has no canvas either, which is
// what the text pane measures with; that falls back the same way, so line breaking
// here is plausible rather than accurate, and nothing below asserts a width.
//
// Run it through ui_web/smoke.sh, which builds the pieces it needs.

const fs = require("fs");
const path = require("path");
const { JSDOM, VirtualConsole } = require("jsdom");

const here = __dirname;
const html = fs
  .readFileSync(path.join(here, "index.html"), "utf8")
  // The page loads the ES module build; this harness requires the node one below.
  .replace(/<script type="module">[\s\S]*?<\/script>/, "");

// jsdom shouts "Not implemented" through its own console for every browser API it
// does not have — `canvas.getContext` is the one this shell asks for. The shell
// already treats a missing canvas as "measure it yourself" and carries on, so the
// stack trace is noise in front of the checks. Anything else still comes through.
const virtualConsole = new VirtualConsole();
virtualConsole.sendTo(console, { omitJSDOMErrors: true });
virtualConsole.on("jsdomError", (error) => {
  if (!/not implemented/i.test(error.message)) console.error(error);
});

const dom = new JSDOM(html, {
  pretendToBeVisual: true,
  url: "http://localhost/",
  virtualConsole,
});

// The generated glue type-checks values with `instanceof Window`, `instanceof
// HTMLButtonElement` and so on, so every DOM constructor has to be a real global.
global.window = dom.window;
for (const key of Object.getOwnPropertyNames(dom.window)) {
  if (key in global) continue;
  try {
    global[key] = dom.window[key];
  } catch {
    // Some window properties are getters that throw outside a browser; skip them.
  }
}
global.document = dom.window.document;

// Downloading is the one thing jsdom will not do: no object URLs, and an anchor
// click that navigates nowhere. Stubbed rather than skipped, so the save path
// still runs — what it produced is checked below.
// Patched on the global rather than on jsdom's window: node has its own `URL` and
// `Blob`, and the loop above left those alone — so the glue reaches node's.
const downloads = [];
globalThis.URL.createObjectURL = (blob) => {
  downloads.push(blob);
  return "blob:smoke";
};
globalThis.URL.revokeObjectURL = () => {};
dom.window.HTMLAnchorElement.prototype.click = function () {
  downloads.at(-1).name = this.download;
};

// The dictionaries spelling is checked with (`ui_web/src/spelling.rs`) are fetched from
// `dictionaries/` beside the page; here that is the repository's own copy.
// The page asks nothing of another host (`doc/local-only.md`), so an absolute URL fails the run.
// The fonts the pages are set in are fetched from `fonts/` the same way: `print/fonts` here.
dom.window.fetch = async (url) => {
  if (/^[a-z]+:\/\//i.test(String(url))) throw new Error(`fetch left the page's own files: ${url}`);
  const name = path.basename(String(url));
  const dir = String(url).startsWith("fonts/") ? "print/fonts" : "spell/dictionaries";
  const file = path.join(here, "..", dir, name);
  if (!fs.existsSync(file)) return { ok: false, status: 404 };
  const bytes = fs.readFileSync(file);
  return {
    ok: true,
    status: 200,
    text: async () => bytes.toString("utf8"),
    arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length),
  };
};

// The print module, which `index.html`'s `grindPrint` imports on first use: here the node build,
// so the text pane draws its pages as it does in a browser. jsdom has no canvas, so a page's
// pixels are missing; everything over and beside them — the caret, the selection, the marks, the
// reader layer — is there.
const print = require(path.join(here, ".smoke/grind_web_print.js"));
dom.window.grindPrint = async () => print;

// Instantiating the module runs `start()`, which wires the page up.
require(path.join(here, ".smoke/grind_web.js"));

const byId = (id) => document.getElementById(id);
const frame = () => new Promise((resolve) => dom.window.requestAnimationFrame(resolve));

// jsdom reports every rectangle as zero, so the viewport is one cell and the only
// cell reliably on screen is the active one — which is the one every check below
// is about anyway.
const shown = () => document.querySelector("td.active").textContent;

// The formula assist band under the formula bar (ui_web/src/sheet/assist.rs).
const assistText = () => byId("assist").textContent;

const press = (key, modifiers = {}) =>
  byId("surface").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...modifiers })
  );

// A real keyboard: every key goes to whatever holds the focus, and one that types goes into a
// field at its caret unless the page claimed it.
const keyboard = async (...keys) => {
  for (const spelled of keys) {
    const shiftKey = spelled.startsWith("Shift+");
    const key = shiftKey ? spelled.slice("Shift+".length) : spelled;
    const at = document.activeElement;
    const typed = at.dispatchEvent(
      new dom.window.KeyboardEvent("keydown", { key, shiftKey, bubbles: true, cancelable: true })
    );
    if (typed && key.length === 1 && "setRangeText" in at) {
      at.setRangeText(key, at.selectionStart, at.selectionEnd, "end");
      at.dispatchEvent(new dom.window.Event("input", { bubbles: true }));
    }
    await frame();
  }
};

// The document pane has its own keyboard: it holds the caret, and every key it
// claims is answered by grind-text rather than by the page.
const typeInDoc = (text) => {
  for (const key of text) pressInDoc(key);
};

const pressInDoc = (key, modifiers = {}) =>
  byId("page").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...modifiers })
  );

// What the document pane is showing, block by block — the same rule as `shown()`:
// read the page, never the core. The pages are pixels, so this is their reader layer, which is
// what a screen reader reads.
const blocks = () =>
  [...document.querySelectorAll("#reader .block")].map((block) => block.textContent);

// Typing into the formula bar the way a user does: the key opens the edit and
// seeds it, and the rest goes in as text, each keystroke firing `input`.
const type = (text) => {
  press(text[0]);
  byId("formula").value = text;
  byId("formula").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
};

// The command palette: Ctrl+K anywhere, then type, then Enter. Dispatched on the
// document because that is where the shell listens for it — in the capture phase,
// so no pane can swallow it.
const palette = (key, modifiers = {}) =>
  document.dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...modifiers })
  );

const paletteType = (text) => {
  byId("palette-input").value = text;
  byId("palette-input").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
};

const paletteRows = () =>
  [...document.querySelectorAll("#palette-list li")].map((row) => row.textContent);

const paletteEnter = () =>
  byId("palette-input").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })
  );

// Running one command, the way a reader does: open, type enough to pick it out, Enter.
const command = async (query) => {
  palette("k", { ctrlKey: true });
  paletteType(query);
  paletteEnter();
  await frame();
};

const press_button = async (id) => {
  byId(id).dispatchEvent(new dom.window.MouseEvent("click", { bubbles: true }));
  await frame();
};

// A clipboard event, with the data object the shell reads. jsdom has no
// ClipboardEvent, so this is an ordinary Event carrying the one property the
// handler asks for — which is all wasm-bindgen's cast looks at.
const clipboardEvent = (kind, text, html) => {
  const types = { "text/plain": text ?? "", "text/html": html ?? "" };
  const data = {
    types,
    get store() {
      return types["text/plain"];
    },
    getData(type) {
      return types[type] ?? "";
    },
    setData(type, value) {
      types[type] = value;
    },
  };
  const event = new dom.window.Event(kind, { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", { value: data });
  document.dispatchEvent(event);
  return data;
};

const enter = async (text) => {
  type(text);
  press("Enter");
  await frame();
};

let failures = 0;
const check = (label, actual, expected) => {
  const ok = JSON.stringify(actual) === JSON.stringify(expected);
  if (!ok) failures += 1;
  console.log(
    `${ok ? "ok  " : "FAIL"} ${label}` +
      (ok
        ? ""
        : `\n       expected ${JSON.stringify(expected)}\n       got      ${JSON.stringify(actual)}`)
  );
};

// A minimal flat ODF document, so the open path is fed a real file rather than a
// mock. Flat rather than a package because a zip cannot be written in a line here —
// the binary path is what the browser's own file picker exercises.
const FODS = `<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0"
    office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
  <office:body><office:spreadsheet>
    <table:table table:name="Opened">
      <table:table-row><table:table-cell office:value-type="string"><text:p>from a file</text:p></table:table-cell></table:table-row>
    </table:table>
  </office:spreadsheet></office:body>
</office:document>`;

// A minimal flat text document, so the text pane is fed a real file too. Its
// kind is read from the bytes, which is why it can be told apart from the
// spreadsheet above without looking at either name.
const FODT = `<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
  <office:body><office:text>
    <text:h text:outline-level="1">Title</text:h>
    <text:p>One paragraph.</text:p>
  </office:text></office:body>
</office:document>`;

// A spreadsheet with a chart in it, so the SVG path is fed a real one.
const CHART = `<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
    xmlns:chart="urn:oasis:names:tc:opendocument:xmlns:chart:1.0"
    xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
    office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
  <office:body><office:spreadsheet>
    <table:table table:name="Sheet1">
      <table:shapes>
        <draw:frame svg:x="1cm" svg:y="1cm" svg:width="8cm" svg:height="5cm">
          <draw:object>
            <office:document office:mimetype="application/vnd.oasis.opendocument.chart">
              <office:body><office:chart>
                <chart:chart svg:width="8cm" svg:height="5cm" chart:class="chart:bar">
                  <chart:plot-area>
                    <chart:axis chart:dimension="x">
                      <chart:categories table:cell-range-address="Sheet1.A1:Sheet1.A2"/>
                    </chart:axis>
                    <chart:axis chart:dimension="y"/>
                    <chart:series chart:class="chart:bar"
                                  chart:values-cell-range-address="Sheet1.B1:Sheet1.B2">
                      <chart:data-point chart:repeated="2"/>
                    </chart:series>
                  </chart:plot-area>
                </chart:chart>
              </office:chart></office:body>
            </office:document>
          </draw:object>
        </draw:frame>
      </table:shapes>
      <table:table-row>
        <table:table-cell office:value-type="string"><text:p>one</text:p></table:table-cell>
        <table:table-cell office:value-type="float" office:value="5"/>
      </table:table-row>
      <table:table-row>
        <table:table-cell office:value-type="string"><text:p>two</text:p></table:table-cell>
        <table:table-cell office:value-type="float" office:value="9"/>
      </table:table-row>
    </table:table>
  </office:spreadsheet></office:body></office:document>`;

// A small table, for the autofilter (§9.4) — a heading and two distinct values, one of
// them repeated, so a filter over it has something to hide.
const FILTER = `<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
  <office:body><office:spreadsheet>
    <table:table table:name="Sheet1">
      <table:table-row><table:table-cell office:value-type="string"><text:p>Fruit</text:p></table:table-cell></table:table-row>
      <table:table-row><table:table-cell office:value-type="string"><text:p>Apple</text:p></table:table-cell></table:table-row>
      <table:table-row><table:table-cell office:value-type="string"><text:p>Banana</text:p></table:table-cell></table:table-row>
      <table:table-row><table:table-cell office:value-type="string"><text:p>Apple</text:p></table:table-cell></table:table-row>
    </table:table>
  </office:spreadsheet></office:body>
</office:document>`;

// A text document with formatting in it — a Title, and a bold run inside a paragraph.
const RICH = `<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
    xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
    office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
  <office:automatic-styles>
    <style:style style:name="T1" style:family="text">
      <style:text-properties fo:font-weight="bold"/>
    </style:style>
  </office:automatic-styles>
  <office:body><office:text>
    <text:p text:style-name="Title">The Title</text:p>
    <text:p>Plain and <text:span text:style-name="T1">bold</text:span>.</text:p>
    <text:h text:outline-level="1">A Heading</text:h>
  </office:text></office:body></office:document>`;

(async () => {
  await frame();

  // The welcome pane: what a page with no document shows, which is what this one has
  // just loaded as. Everything below needs a document, so the first thing done here is
  // the first thing a reader does — pick one of the three cards.
  check("the page opens on the welcome pane", byId("welcome").hidden, false);
  check("with no grid behind it", byId("surface").hidden, true);
  check("and no document pane either", byId("page").hidden, true);
  check("the formula bar is not there yet", byId("formula-bar").hidden, true);
  check("nor is Save, with nothing to save", byId("save").hidden, true);
  check("it offers three ways to get a document",
        document.querySelectorAll(".welcome-inner > .welcome-cards > .welcome-card").length, 3);
  check("and the starters to begin from",
        [...document.querySelectorAll("#welcome-starters-list .welcome-card-title")].map((t) => t.textContent),
        ["Monthly budget", "Shared expenses", "Letter", "Meeting notes"]);
  // No server answered the probe (`ui_web/src/server.rs`), so the page says nothing about one.
  check("and nothing about a server that is not there", byId("welcome-server").hidden, true);

  // The palette over it offers those three and nothing that needs a document.
  palette("k", { ctrlKey: true });
  check("the palette offers the three start verbs and the starters", paletteRows().length, 7);
  check("and nothing that would need a document",
        paletteRows().some((row) => row.startsWith("Bold") || row.startsWith("Recalculate")), false);
  palette("Escape");

  await press_button("welcome-sheet");
  check("the first card opens a spreadsheet", byId("surface").hidden, false);
  check("and puts the welcome pane away", byId("welcome").hidden, true);
  check("the formula bar comes with it", byId("formula-bar").hidden, false);

  check("the grid is drawn from the core", document.querySelectorAll("td.cell").length > 0, true);
  check("the address follows the selection", byId("address").value, "A1");

  await enter("12");
  check("Enter moves down", byId("address").value, "A2");
  await enter("30");

  press("ArrowUp");
  press("ArrowUp");
  await frame();
  check("the arrows move", byId("address").value, "A1");
  check("typing reaches the core", shown(), "12");

  press("ArrowRight");
  await frame();
  // The formula bar speaks A1; the document stores ODF's own syntax. That
  // conversion is the core's, and this is the check that the shell uses it.
  type("=SUM(A1:A2)");
  await frame();
  const edited = document.querySelector("td.active");
  check("the cell being typed in shows the text and the caret after it",
    [edited.textContent, edited.lastChild?.className], ["=SUM(A1:A2)", "caret"]);
  press("Enter");
  press("ArrowUp");
  await frame();
  check("a formula is evaluated", shown(), "42");
  check("and shown back in A1 form", byId("formula").value, "=SUM(A1:A2)");
  check("and read in plain words beside the bar", byId("summary").textContent.includes("Sum(Number: A1:A2)"), true);
  await command("Explain this formula in words");
  await frame();
  // jsdom has no `showModal`, so what is checked is what the dialog was filled with.
  check("Explain unfolds it in a dialog", byId("explain").textContent.includes("B1 explained") && byId("explain").textContent.includes("Sum"), true);
  await command("Read formulas in plain words");
  await frame();
  check("and the reading can be turned off", byId("summary").textContent.includes("Sum(Number"), false);
  await command("Read formulas in plain words");
  await frame();
  const ownPrompt = dom.window.prompt;
  dom.window.prompt = () => "sum";
  await command("Find a calculation");
  await frame();
  dom.window.prompt = ownPrompt;
  check("Find a calculation lists the formulas that match", byId("problems").textContent.includes("=SUM(A1:A2)"), true);
  byId("problems").querySelector(".problem").click();
  await frame();
  check("and a row is a jump back to its cell", byId("address").value, "B1");

  // Trace dependencies: B1 reads A1:A2. The list is the problems pane's; the marks are on the grid
  // once the pane gives it back, which jsdom, with no layout, draws one cell of: the active one.
  const drawn = () => document.querySelector("td.cell");
  await command("Trace dependencies");
  await frame();
  check("Trace dependencies lists what the cell reads",
        byId("problems").textContent.includes("Sheet1.A1:A2"), true);
  byId("problems").querySelector(".problem[data-address]").click();
  await frame();
  check("a row goes to its cells", byId("address").value, "A1:A2");
  check("and they stay marked, heavier one step away",
        [drawn()?.dataset.trace, drawn()?.hasAttribute("data-trace-direct")], ["reads", true]);
  await command("Trace dependencies");
  await frame();
  check("tracing A1 lists what reads it", byId("problems").textContent.includes("Sheet1.B1"), true);
  byId("problems").querySelector('.problem[data-address="Sheet1.B1"]').click();
  await frame();
  check("and its reader is a jump too", byId("address").value, "B1");
  check("marked as reading it", drawn()?.dataset.trace, "read-by");
  await command("Trace dependencies");
  await command("Trace dependencies");
  await frame();
  check("asked again while it shows, the trace goes",
        document.querySelectorAll("td[data-trace]").length, 0);
  check("and so does its list", byId("problems").hidden, true);

  type("=SUM(");
  press("Enter");
  await frame();
  check("a bad formula keeps the edit open", byId("message").textContent !== "", true);
  press("Escape");
  await frame();
  check("Escape leaves the cell alone", shown(), "42");

  // The status bar says how this document spells a number, and an entry in the other spelling is
  // read anyway and said (`sheet/src/reading.rs`). Both steps are undone, so the cell is as it was.
  check("the status bar says how numbers are spelled", byId("numbers").textContent, "1,234.5");
  // Beside it, the spelling language, saying that it is that, which opens the choice.
  check("and which language spelling is checked in", byId("spelling-picker").textContent, "Spelling: all");
  byId("spelling-picker").click();
  await frame();
  check("which opens the choice", byId("palette-input").value, "Spelling: ");
  check("of every language", paletteRows().some((row) => row.includes("Deutsch")), true);
  palette("Escape");
  await frame();
  // The personal dictionary: a word added through the prompt is a row to remove it by.
  const wordPrompt = dom.window.prompt;
  dom.window.prompt = () => "Grindwort";
  await command("add a word to your dictionary");
  await frame();
  dom.window.prompt = wordPrompt;
  check("a word goes into your dictionary", byId("message").textContent, "Grindwort added to your dictionary");
  check("and is kept", dom.window.localStorage.getItem("grind.spelling.words"), "Grindwort");
  await command("your dictionary");
  await frame();
  check("which lists it, ready to remove", paletteRows().some((row) => row.includes("Remove from your dictionary: Grindwort")), true);
  paletteEnter();
  await frame();
  check("and picking it removes it", dom.window.localStorage.getItem("grind.spelling.words"), "");
  const localePrompt = dom.window.prompt;
  dom.window.prompt = () => "de-DE";
  await command("Document locale");
  await frame();
  dom.window.prompt = localePrompt;
  check("and follows the document's locale", byId("numbers").textContent, "1.234,5 \u00b7 de-DE");
  type("2.5");
  press("Enter");
  await frame();
  check("the other decimal sign is read, and said",
    byId("message").textContent.startsWith("Read 2.5 as 2,5"), true);
  press("ArrowUp");
  await command("Undo");
  await command("Undo");
  await frame();
  check("and both come back off", [shown(), byId("numbers").textContent], ["42", "1,234.5"]);

  const ground = () => document.querySelector("td.active").getAttribute("style") ?? "";
  const barTile = (at) => byId("bars-colors").querySelectorAll("button")[at];
  const used = (id, how) => {
    how(byId(id));
    byId(id).dispatchEvent(new dom.window.Event("change", { bubbles: true }));
    return frame();
  };
  await command("Data bars");
  await frame();
  check("data bars are chosen in a popover", [byId("bars-menu").hidden, byId("bars-remove").disabled], [false, true]);
  check("from six colours, each a picture of bars", [6, true], [
    byId("bars-colors").querySelectorAll("button").length,
    barTile(1).innerHTML.includes("linear-gradient"),
  ]);
  barTile(1).click();
  await frame();
  check("a click draws them behind the number", [ground().includes("linear-gradient"), shown()], [true, "42"]);
  check("and says which it was", [barTile(0), barTile(1)].map((tile) => tile.getAttribute("aria-pressed")), ["false", "true"]);
  await used("bars-number", (box) => { box.checked = false; });
  check("the number can be left out", ground().includes("color:transparent"), true);
  await used("bars-to", (list) => { list.value = "2"; });
  check("an end that is a number asks for it", [byId("bars-to-value").hidden, byId("bars-to-value").value], [false, "100"]);
  await used("bars-to-value", (field) => { field.value = "wide"; });
  check("and what is none is said there", byId("bars-wrong").textContent.includes("wide"), true);
  byId("bars-remove").click();
  await frame();
  check("Remove takes them away and closes it", [ground().includes("linear-gradient"), byId("bars-menu").hidden], [false, true]);
  for (let step = 0; step < 4; step++) await command("Undo");

  type("=SU");
  await frame();
  check("the assist band offers a completion for a prefix", assistText().includes("SUM"), true);
  const heard = () => byId("assist-said").textContent;
  check("and says the one Tab takes", /^\w+, .+\. 1 of \d+, Tab accepts$/.test(heard()), true);
  check("the cell mirrors the formula bar while it offers", shown(), "=SU");
  press("Escape");
  await frame();
  check("Escape dismisses the offers rather than the edit", [byId("assist").hidden, heard()], [true, ""]);
  check("and the edit stays open", shown(), "=SU");
  press("Escape");
  await frame();
  check("a second Escape leaves the cell alone", shown(), "42");

  // "SU" offers several functions; Tab takes whichever is first (the catalog's own order —
  // this shell has no ranking of its own) and leaves the caret inside its argument list.
  type("=SU");
  press("Tab");
  await frame();
  const accepted = byId("formula").value;
  check("Tab accepts the highlighted offer and opens its parenthesis", accepted.endsWith("("), true);
  check(
    "and the band becomes the signature of the call the caret is now in",
    document.querySelector("#assist .strong") !== null,
    true
  );
  press("Escape");
  await frame();
  check("Escape leaves the cell alone again", shown(), "42");

  press("z", { ctrlKey: true });
  await frame();
  check("Ctrl+Z undoes", shown(), "");
  check("and Redo says what it brings back", byId("redo").title.startsWith("Redo Typing in B1"), true);
  check("and lights up the cell it brought back", document.querySelectorAll(".cell.touched").length, 1);
  press("z", { ctrlKey: true, shiftKey: true });
  await frame();
  check("Ctrl+Shift+Z redoes", shown(), "42");
  press("z", { metaKey: true });
  await frame();
  check("⌘Z is the same shortcut", shown(), "");
  check("the buttons follow the history", byId("redo").disabled, false);

  press("y", { ctrlKey: true });
  await frame();

  // A key the browser owns must not be typed into a cell.
  press("t", { ctrlKey: true });
  await frame();
  check("browser shortcuts are not typed", byId("address").value, "B1");
  check("nothing was entered", shown(), "42");

  press("Delete");
  await frame();
  check("Delete clears the selection", shown(), "");

  // Saving: the bytes the core produced, not the download the browser refuses to
  // perform. Flat by default (doc/flat-first.md), so what comes out is XML rather
  // than a zip — the one place in this file that would notice the decision changing.
  byId("save").dispatchEvent(new dom.window.MouseEvent("click", { bubbles: true }));
  await frame();
  check("saving names the download", downloads.at(-1).name, "untitled.fods");
  const saved = new TextDecoder().decode(await downloads.at(-1).arrayBuffer());
  check("and produces flat ODF, not a zip", saved.slice(0, 5), "<?xml");
  check("which says what kind of document it is",
        saved.includes("opendocument.spreadsheet"), true);

  // Rule 5, end to end: a document arrives as bytes and there is no path anywhere.
  // Node's `File`, not jsdom's: jsdom's has no `arrayBuffer()`, which is the one
  // method this path needs and the one every browser has.
  const file = new File([FODS], "opened.fods", { type: "text/xml" });
  Object.defineProperty(byId("file-input"), "files", { value: [file], configurable: true });
  byId("file-input").dispatchEvent(new dom.window.Event("change", { bubbles: true }));
  await frame();
  await frame();
  check("opening a document works with no filesystem", shown(), "from a file");
  // On its tab — the status line no longer repeats it, since the tab beside it already says it.
  check("and the sheet's own name is shown", byId("tabs").textContent.includes("Opened"), true);
  check("and one cell leaves the status line quiet", byId("summary").textContent, "");
  check("the name travels with it", byId("name").textContent, "opened.fods");

  // --- the word processor -------------------------------------------------
  //
  // R10: every document type reaches every shell. One bundle, and which pane is
  // showing is decided by `grind_core::kind` from the bytes — never the name.
  const openFile = async (name, content) => {
    const file = new File([content], name, { type: "text/xml" });
    Object.defineProperty(byId("file-input"), "files", { value: [file], configurable: true });
    byId("file-input").dispatchEvent(new dom.window.Event("change", { bubbles: true }));
    await frame();
    await frame();
  };

  await openFile("notes.fodt", FODT);
  // The first text document fetches the fonts and the print module, and sets its pages.
  for (let i = 0; i < 600 && !byId("flow").classList.contains("paged"); i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 50));
    await frame();
  }
  await frame();
  check("then shows them", byId("flow").classList.contains("paged"), true);
  check("a text document opens the document pane", byId("page").hidden, false);
  check("and puts the grid away", byId("surface").hidden, true);
  check("the formula bar goes with the grid", byId("formula-bar").hidden, true);
  check("the document is drawn from the core", blocks(), ["Title", "One paragraph."]);

  // Typing: every key is `App::insert_text`, and the caret is an element in the line.
  pressInDoc("ArrowDown");
  pressInDoc("End");
  typeInDoc(" More.");
  await frame();
  check("typing reaches the core", blocks(), ["Title", "One paragraph. More."]);
  check("the caret is in the document", document.querySelectorAll("#caret").length, 1);

  // Enter splits a block and Backspace at the front joins it back — the two edits
  // that make a flat sequence of blocks behave like one flow of text.
  pressInDoc("Enter");
  await frame();
  check("Enter splits a block", blocks().length, 3);
  pressInDoc("Backspace");
  await frame();
  check("Backspace at the front joins it back", blocks(), ["Title", "One paragraph. More."]);

  // The chrome's shortcuts work in both panes and reach the core that is showing.
  pressInDoc("z", { ctrlKey: true });
  await frame();
  check("Ctrl+Z undoes in whichever document is open", blocks().length, 3);
  check("and lights up what it wrote", document.querySelectorAll(".band.touched").length > 0, true);

  // Link…, with nothing selected, puts the address in as its own link (`App::link_here`).
  pressInDoc("Home");
  const linkPrompt = dom.window.prompt;
  dom.window.prompt = () => "#top";
  palette("k", { ctrlKey: true });
  paletteType("Link…");
  paletteEnter();
  await frame();
  dom.window.prompt = linkPrompt;
  check("Link… puts the address in", blocks().some((b) => b.startsWith("#top")), true);

  // A right click on the page opens our menu, and the paragraph's verbs are in it.
  const asked = new dom.window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 });
  byId("page").dispatchEvent(asked);
  check("a right click on the page is ours", asked.defaultPrevented, true);
  check("and offers the paragraph's verbs",
    byId("context-menu").querySelector('[data-command="block.down"]') !== null, true);
  byId("context-menu").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })
  );
  check("Escape closes the page's menu", byId("context-menu").hidden, true);

  byId("save").dispatchEvent(new dom.window.MouseEvent("click", { bubbles: true }));
  await frame();
  check("saving names the download after the document", downloads.at(-1).name, "notes.fodt");
  const written = await downloads.at(-1).text();
  check("and writes a flat text document", written.includes("office:text"), true);
  check("with the link in it", written.includes('xlink:href="#top"'), true);

  // Back to a spreadsheet: the same bundle, the same buttons, the other pane.
  await openFile("again.fods", FODS);
  check("a spreadsheet brings the grid back", byId("surface").hidden, false);
  check("and the document pane goes away", byId("page").hidden, true);
  check("with the sheet drawn again", shown(), "from a file");

  // --- the command palette ------------------------------------------------
  //
  // This shell's menu bar. Every verb either pane has is in it, it is the only way
  // to reach some of them, and it doubles as the go-to box.
  palette("k", { ctrlKey: true });
  check("Ctrl+K opens the palette", byId("palette").hidden, false);
  check("and it starts with the common commands", paletteRows().length > 0, true);
  paletteType("bol");
  check("typing filters it", paletteRows()[0].startsWith("Bold"), true);
  palette("Escape");
  check("Escape closes it", byId("palette").hidden, true);

  // Going somewhere: an address typed into the palette is a destination, not a verb.
  await openFile("again2.fods", FODS);
  palette("k", { ctrlKey: true });
  paletteType("C7");
  check("an address is offered as somewhere to go", paletteRows()[0].startsWith("Go to C7"), true);
  paletteEnter();
  await frame();
  check("and going there moves the selection", byId("address").value, "C7");

  // The address box is the other half of the same idea, for people who reach for it.
  byId("address").value = "B2";
  byId("address").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })
  );
  await frame();
  check("the address box goes where it is told", byId("address").value, "B2");

  // --- find and replace (`grind_sheet::find`) --------------------------------
  //
  // The palette is the find box: a word lists the cells holding it after the verbs, F3 steps
  // on from there, and Ctrl+H asks twice and replaces in every cell as one undo step.
  await enter("apples");
  await enter("Apples pie");
  palette("f", { ctrlKey: true });
  check("Ctrl+F opens the palette over a sheet", byId("palette").hidden, false);
  paletteType("apples");
  const holding = paletteRows().filter((row) => row.startsWith("Opened.B"));
  check("it lists the cells holding the word, whatever their case", holding.length, 2);
  check("in reading order", holding[0].startsWith("Opened.B2"), true);
  paletteEnter();
  await frame();
  check("picking one goes there", byId("address").value, "B2");
  check("and says where it is among them", byId("message").textContent.startsWith("1 of 2"), true);
  press("F3");
  await frame();
  check("F3 steps on", byId("address").value, "B3");
  press("F3");
  await frame();
  check("and wraps", byId("address").value, "B2");
  press("F3", { shiftKey: true });
  await frame();
  check("Shift+F3 steps back, wrapping too", byId("address").value, "B3");

  const answers = ["apples", "Pears"];
  const realPrompt = dom.window.prompt;
  dom.window.prompt = () => answers.shift();
  press("h", { ctrlKey: true });
  await frame();
  dom.window.prompt = realPrompt;
  check("Ctrl+H replaces in every cell", shown(), "Pears pie");
  check("and says how many", byId("message").textContent.startsWith("Replaced in 2 cells"), true);
  press("z", { ctrlKey: true });
  await frame();
  check("one Ctrl+Z takes the whole replace back", shown(), "Apples pie");

  // --- formatting -----------------------------------------------------------
  //
  // The toolbar and the palette run the same command id, so this checks both.
  await enter("7");
  press("ArrowUp");
  await frame();
  await press_button("s-bold");
  check("the toolbar makes a cell bold", document.querySelector("td.active").getAttribute("style").includes("font-weight:bold"), true);
  check("and the toggle shows it", byId("s-bold").getAttribute("aria-pressed"), "true");
  await press_button("s-bold");
  check("pressing it again turns it off", byId("s-bold").getAttribute("aria-pressed"), "false");
  await press_button("s-underline");
  check("the toolbar underlines a cell", document.querySelector("td.active").getAttribute("style").includes("underline"), true);
  check("and that toggle shows it", byId("s-underline").getAttribute("aria-pressed"), "true");
  await press_button("s-underline");
  check("and takes it off again", byId("s-underline").getAttribute("aria-pressed"), "false");
  await press_button("s-indent");
  check("Increase indent indents a cell by one level", document.querySelector("td.active").getAttribute("style").includes("text-indent:0.265cm"), true);
  await press_button("s-outdent");
  check("and Decrease indent takes it back to none", (document.querySelector("td.active").getAttribute("style") || "").includes("text-indent"), false);
  await command("Rotate text up");
  const turned = () => document.querySelector("td.active .turned");
  check("Rotate text up turns the cell's text", turned() && turned().getAttribute("style"), "transform:rotate(-90deg)");
  await command("No rotation");
  check("and No rotation sets it level", turned(), null);
  // jsdom has no `showModal` here yet, so what is checked is what the dialog was filled with.
  await command("Keyboard shortcuts");
  check("the shortcut list names the grid's moves", byId("keys").textContent.includes("Ctrl+Arrows"), true);
  // A wrapped cell grows its row, and the row is given that height, so the rows counted onto the
  // surface are the rows drawn on it.
  await enter("a sentence long enough to need three lines in one column");
  press("ArrowUp");
  await frame();
  await command("Wrap text");
  const row = document.querySelector("td.active").parentElement;
  check("a wrapped cell's row is given the height it grows to",
    parseFloat((row.getAttribute("style") || "").replace("height:", "")) > 24, true);
  await command("Wrap text");
  check("and back to the default when it no longer wraps",
    document.querySelector("td.active").parentElement.getAttribute("style"), null);

  await enter("12345");
  press("ArrowUp");
  await frame();
  await command("Group thousands");
  await frame();
  check("Group thousands puts the separator in", shown(), "12,345");
  await command("Group thousands");
  await frame();
  check("and takes it out again", shown(), "12345");
  await enter("7");
  press("ArrowUp");
  await frame();
  await command("Number: per cent");
  await frame();
  check("a number format changes what is shown", shown(), "700%");
  check("and the picker reports it", byId("s-format").value, "format.percent");
  await command("Number: currency, Swiss franc");
  await frame();
  check("a currency is found by its name", shown(), "7.00\u00a0CHF");
  check("and the picker reports that one", byId("s-format").value, "format.currency-CHF");
  await command("Number: general");
  await frame();
  check("General puts it back", shown(), "7");
  palette("k", { ctrlKey: true });
  check("the palette offers what it ran last first", paletteRows()[0].startsWith("Number: general"), true);
  check("then the one before", paletteRows()[1].startsWith("Number: currency, Swiss franc"), true);
  palette("Escape");

  // --- the clipboard --------------------------------------------------------
  //
  // The browser's own events, which is the path Ctrl+C actually takes.
  const copied = clipboardEvent("copy");
  check("copying writes the cell's own input text", copied.store, "7");
  check("and an HTML table of it beside", copied.types["text/html"].includes("<td>7</td>"), true);
  press("ArrowDown");
  await frame();
  clipboardEvent("paste", "11\t12\n13\t14");
  await frame();
  check("pasting enters a rectangle from where it started", shown(), "11");
  press("ArrowRight");
  await frame();
  check("across", shown(), "12");
  press("ArrowDown");
  await frame();
  check("and down", shown(), "14");
  press("ArrowDown");
  await frame();
  clipboardEvent("paste", "", "<table><tr><td>From <b>a page</b></td></tr></table>");
  await frame();
  check("an HTML table pastes as cells", shown(), "From a page");

  // F4 cycles the `$` markers of the reference at the caret (`assist::cycle_absolute`).
  type("=A1+B2");
  byId("formula").setSelectionRange(6, 6);
  const f4 = () =>
    byId("formula").dispatchEvent(
      new dom.window.KeyboardEvent("keydown", { key: "F4", bubbles: true, cancelable: true })
    );
  f4();
  check("F4 makes the reference at the caret absolute", byId("formula").value, "=A1+$B$2");
  f4();
  check("and then fixes only its row", byId("formula").value, "=A1+B$2");
  press("Escape");
  await frame();

  // Insert rows above the active cell, and take them away again (`App::insert_rows`).
  await enter("41");
  press("ArrowUp");
  await frame();
  await command("Insert rows above");
  check("a row inserted above pushes the cell down", shown(), "");
  press("ArrowDown");
  await frame();
  check("to the row below", shown(), "41");
  press("ArrowUp");
  await frame();
  await command("Delete rows");
  check("and deleting the empty row brings it back up", shown(), "41");
  await command("Insert columns left");
  check("a column inserted to the left pushes the cell right", shown(), "");
  press("ArrowRight");
  await frame();
  check("into the next column", shown(), "41");
  press("ArrowLeft");
  await frame();
  await command("Delete columns");
  check("and deleting the empty column brings it back", shown(), "41");

  // --- charts ---------------------------------------------------------------
  //
  // Drawn as SVG from the same `ChartData` and the same scale the GTK shell uses.
  await openFile("chart.fods", CHART);
  check("a chart in the file is drawn", document.querySelectorAll("#charts .chart svg").length, 1);
  check("with a mark per bar", document.querySelectorAll("#charts .chart svg path").length, 2);

  // --- the autofilter (§9.4) -------------------------------------------------
  //
  // A field's own dropdown, built and drawn under the
  // header cell that opened it.
  const goTo = async (address) => {
    byId("address").value = address;
    byId("address").dispatchEvent(
      new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })
    );
    await frame();
  };
  const rowStyle = () => byId("body").querySelector("tr").getAttribute("style") || "";
  const filterLabels = () =>
    [...document.querySelectorAll("#filter-list .filter-row span")].map((s) => s.textContent);

  // Sorting the table the cursor is in by the cursor's column (`nav::sort`), and back.
  await goTo("B1");
  await command("Sort descending");
  await goTo("A1");
  check("sort descending puts the larger number's row first", shown(), "two");
  await goTo("B1");
  await command("Sort ascending");
  await goTo("A1");
  check("and sort ascending puts it back", shown(), "one");
  check("a sort says what it did", byId("message").textContent.startsWith("Sorted "), true);
  check("with Undo beside it", byId("message-undo").hidden, false);
  byId("message-undo").click();
  await frame();
  await goTo("A1");
  check("which takes the sort back", shown(), "two");
  check("and goes away", byId("message-undo").hidden, true);
  press("z", { ctrlKey: true, shiftKey: true });
  await frame();

  // The fill handle: double-clicked beside a filled column, it fills down as far as that goes.
  await goTo("J1");
  await enter("x");
  await enter("x");
  await enter("x");
  await goTo("K1");
  await enter("each");
  await goTo("K1");
  const handle = document.querySelector(".fill-handle");
  check("the selection's last cell carries the fill handle", handle !== null, true);
  handle.dispatchEvent(new dom.window.MouseEvent("mousedown", { bubbles: true, detail: 2 }));
  await frame();
  await goTo("K3");
  check("double-clicking it fills down beside the filled column", shown(), "each");
  press("z", { ctrlKey: true });
  await frame();

  // A tab let go on another moves its sheet there, one undo step.
  await command("Add a sheet");
  await frame();
  const tabNames = () => [...document.querySelectorAll("#tabs button.tab")].map((t) => t.textContent);
  const [firstTab, addedTab] = document.querySelectorAll("#tabs button.tab");
  const added = addedTab.textContent;
  addedTab.dispatchEvent(new dom.window.MouseEvent("mousedown", { bubbles: true }));
  firstTab.dispatchEvent(new dom.window.MouseEvent("mouseup", { bubbles: true }));
  await frame();
  check("a tab dragged onto the first moves its sheet there", tabNames()[0], added);
  press("z", { ctrlKey: true });
  await frame();
  check("and undo moves it back", tabNames()[1], added);
  press("z", { ctrlKey: true });
  await frame();
  document.querySelector("#tabs button.tab").click();
  await frame();

  // Paste Special: the clipboard's number multiplies the cell under it, one undo step.
  Object.defineProperty(dom.window.navigator, "clipboard", {
    configurable: true,
    value: { readText: async () => "10", writeText: async () => {} },
  });
  await goTo("H1");
  await enter("4");
  await goTo("H1");
  await command("Paste multiplying");
  await frame();
  await frame();
  await new Promise((r) => setTimeout(r, 50));
  await frame();
  check("Paste multiplying multiplies the cell under it", shown(), "40");
  press("z", { ctrlKey: true });
  await frame();
  press("z", { ctrlKey: true });
  await frame();

  // The summary copies its total and, from the palette, writes totals under the selection.
  await goTo("B1:B2");
  await command("Insert sum below");
  await goTo("B3");
  check("Insert sum below writes the total under the selection", byId("formula").value.startsWith("=SUM("), true);
  press("z", { ctrlKey: true });
  await frame();

  // Freezing at the active cell keeps the rows above it and the columns left of it in place.
  await goTo("B2");
  await command("Freeze rows and columns");
  check("freezing marks the frozen column's edge",
    document.querySelectorAll(".frozen-right").length > 0, true);
  check("and the frozen row's", document.querySelectorAll(".frozen-below").length > 0, true);
  await command("Freeze rows and columns");
  check("and freezing again unfreezes",
    document.querySelectorAll(".frozen-right, .frozen-below").length, 0);

  // Scrolling past a first row that reads as headings offers once to freeze row 1.
  await command("Add a sheet");
  await goTo("A1");
  await enter("Item");
  await goTo("B1");
  await enter("Amount");
  await goTo("A2");
  await enter("Rent");
  await goTo("B2");
  await enter("1200");
  await goTo("A1");
  byId("message").textContent = "";
  byId("surface").dispatchEvent(
    new dom.window.WheelEvent("wheel", { deltaY: 100, bubbles: true, cancelable: true })
  );
  await frame();
  check("scrolling past a header row offers to freeze row 1", byId("message-freeze").hidden, false);
  byId("message-freeze").click();
  await frame();
  check("clicking Freeze Row 1 freezes it", document.querySelectorAll(".frozen-below").length > 0, true);
  check("and clears the offer", byId("message-freeze").hidden, true);
  await goTo("D9");
  await enter("30.12.26");
  await goTo("D9");
  check("a two-digit year stays text", shown(), "30.12.26");
  check("and a button offers the date", byId("message-reread").textContent, "Make It a Date");
  byId("message-reread").click();
  await frame();
  check("which it then is", shown(), "2026-12-30");
  check("and the button goes", byId("message-reread").hidden, true);
  press("z", { ctrlKey: true });
  await frame();
  press("z", { ctrlKey: true });
  await frame();
  // Today's date: with its key, in a cell and into a formula, and picked from the calendar.
  const now = new Date();
  const today = [now.getFullYear(), now.getMonth() + 1, now.getDate()];
  const iso = today.map((part) => String(part).padStart(2, "0")).join("-");
  press(";", { ctrlKey: true, shiftKey: true });
  await frame();
  check("Ctrl+; enters today's date", shown(), iso);
  type("=TODAY()-");
  const inBar = (key, modifiers) =>
    byId("formula").dispatchEvent(
      new dom.window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...modifiers })
    );
  inBar(";", { ctrlKey: true });
  check("and a date a formula can use", byId("formula").value, `=TODAY()-DATE(${today.join(";")})`);
  inBar("Enter");
  await frame();
  await goTo("D9");
  // No days, in a cell that shows a date.
  check("which is the day TODAY() has", shown(), "1899-12-30");
  await enter("2026-12-30");
  await goTo("D9");
  press("ArrowDown", { altKey: true });
  await frame();
  check("Alt+Down on a date offers the calendar", byId("date-menu").hidden, false);
  check("on that date", byId("date-input").value, "2026-12-30");
  byId("date-input").value = "2027-02-28";
  byId("date-input").dispatchEvent(new dom.window.Event("change", { bubbles: true }));
  await frame();
  check("a day picked is entered", shown(), "2027-02-28");
  check("and the calendar goes", byId("date-menu").hidden, true);
  for (let step = 0; step < 4; step++) {
    press("z", { ctrlKey: true });
    await frame();
  }
  await goTo("A1");
  await command("Freeze rows and columns");
  await frame();
  byId("surface").dispatchEvent(
    new dom.window.WheelEvent("wheel", { deltaY: 100, bubbles: true, cancelable: true })
  );
  await frame();
  check("scrolling past it again does not repeat the offer", byId("message-freeze").hidden, true);

  // A selected error cell names the text cell that caused it, and the button goes there.
  await goTo("D1");
  await enter("n/a");
  await goTo("E1");
  await enter("=D1*2");
  await goTo("E1");
  check("an error cell names its cause", byId("error-cause").textContent, 'D1 is text: "n/a"');
  byId("error-cause").click();
  await frame();
  check("and the cause is a way there", byId("address").value, "D1");
  check("where nothing is explained", byId("error-cause").hidden, true);
  document.querySelector("#tabs button.tab").click();
  await frame();

  // Findings marked in their cells' corners, and only while asked for. jsdom lays nothing
  // out, so the grid it draws is the active cell alone: the check stands on the cell itself.
  await goTo("D5");
  await enter("=Z99+1");
  await goTo("D5");
  const marked = () => document.querySelector("td.active").getAttribute("data-finding");
  check("a formula over an empty cell is not marked unasked", marked(), null);
  await command("Mark cells with findings");
  check("and marked when asked", marked(), "warning");
  await command("Mark cells with findings");
  check("and unmarked again", marked(), null);
  press("Delete");
  await frame();

  // A comment: asked for, marked in its cell's corner, said beside the sheet, and taken away.
  await goTo("D5");
  const commentPrompt = dom.window.prompt;
  dom.window.prompt = () => "Check with Ana";
  await command("Comment on this cell…");
  const noted = () => document.querySelector("td.active .comment-mark") !== null;
  check("a cell with a comment is marked", noted(), true);
  check("and its tooltip is the comment", document.querySelector("td.active").title, "Check with Ana");
  dom.window.prompt = () => "";
  await command("Comment on this cell…");
  check("and an emptied comment is gone", noted(), false);
  // A link: drawn as one, its address in the tooltip, and opened in a tab of its own on Ctrl+click.
  dom.window.prompt = () => "https://example.org/?a=1&b=2";
  await command("Link this cell…");
  const linked = document.querySelector("td.active");
  check("a linked cell says where it goes", linked.title, "\u2192 https://example.org/?a=1&b=2");
  check("and is underlined", linked.outerHTML.includes("underline"), true);
  const open = dom.window.open;
  const opened = [];
  dom.window.open = (...what) => (opened.push(what.join(" ")), null);
  const clickLink = (keys) => {
    const cell = document.querySelector("td.active");
    cell.dispatchEvent(new dom.window.MouseEvent("mousedown", { bubbles: true, detail: 1, ...keys }));
    document.dispatchEvent(new dom.window.MouseEvent("mouseup", { bubbles: true }));
  };
  clickLink({});
  check("a plain click only selects it", opened.length, 0);
  clickLink({ ctrlKey: true });
  check("and Ctrl+click opens it", opened.join(), "https://example.org/?a=1&b=2 _blank noopener,noreferrer");
  dom.window.prompt = () => "javascript:alert(1)";
  await command("Link this cell…");
  await command("Open link");
  check("a script is not opened", opened.length, 1);
  dom.window.prompt = () => "";
  await command("Link this cell…");
  dom.window.open = open;
  // What a cell accepts: a list set, opened with its key, walked and picked from; what is not on it
  // is refused and stays in the formula bar.
  dom.window.prompt = () => "red, green";
  await command("Accepted entries…");
  check("a cell with a list has its button", document.querySelectorAll("button.list-btn").length, 1);
  press("ArrowDown", { altKey: true });
  await frame();
  const entries = () => [...document.querySelectorAll("#list-menu button")];
  check("Alt+Down offers the list", entries().map((row) => row.textContent), ["red", "green"]);
  const inList = (key) =>
    document.activeElement.dispatchEvent(
      new dom.window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })
    );
  inList("ArrowDown");
  check("and the arrows walk it", document.activeElement.textContent, "green");
  document.activeElement.click();
  await frame();
  check("a picked entry is typed", document.querySelector("td.active").textContent, "green");
  check("and the list is gone", byId("list-menu").hidden, true);
  type("blue");
  byId("formula").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })
  );
  await frame();
  check("another entry is refused", byId("message").textContent.includes("accepts one of red, green"), true);
  check("and stays in the editor", byId("formula").value, "blue");
  byId("formula").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })
  );
  await frame();
  dom.window.prompt = () => "";
  await command("Accepted entries…");
  check("and an emptied rule takes the button", document.querySelectorAll("button.list-btn").length, 0);
  await command("Clear contents");
  dom.window.prompt = commentPrompt;

  // Fit on open is remembered and says what it did each way.
  await command("Fit on open");
  check("fit on open turns on", byId("message").textContent.startsWith("Fit on open: on"), true);
  await command("Fit on open");
  check("and off", byId("message").textContent.startsWith("Fit on open: off"), true);

  // A chart's preview: the dialog draws it, and nothing is written until Insert.
  await goTo("A1:B2");
  await command("Preview the chart");
  const preview = document.querySelector(".chart-preview");
  check("the preview dialog opens", preview !== null, true);
  check("it draws the chart", preview && preview.querySelectorAll("svg").length, 1);
  check("and writes nothing", document.querySelectorAll("#charts .chart").length, 1);
  // The kinds GNOME's dialog offers: pressing Pie redraws the picture as one, and Insert
  // inserts that kind.
  const pieButton = preview.querySelector('button[data-kind="pie"]');
  check("the preview offers every kind", preview.querySelectorAll("button[data-kind]").length, 4);
  pieButton.dispatchEvent(new dom.window.MouseEvent("click", { bubbles: true }));
  check("Pie is pressed", pieButton.getAttribute("aria-pressed"), "true");
  check("and the picture is a pie", preview.querySelectorAll("svg path").length > 0, true);
  [...preview.querySelectorAll("button")]
    .find((b) => b.textContent === "Insert")
    .dispatchEvent(new dom.window.MouseEvent("click", { bubbles: true }));
  await frame();
  check("Insert closes it", document.querySelector(".chart-preview"), null);
  check("and inserts the chart", document.querySelectorAll("#charts .chart").length, 2);
  check(
    "as a pie",
    [...document.querySelectorAll("#charts .chart")].pop().querySelectorAll("svg path").length > 0,
    true
  );
  await command("Make the chart a bar chart");
  await frame();
  check("the palette turns it into bars", byId("message").textContent.includes("bar chart"), true);

  // With nothing selected the chart verbs mean the last chart: moved to the active cell.
  const lastChart = () => [...document.querySelectorAll("#charts .chart")].pop();
  const before = lastChart().getAttribute("style");
  await goTo("D10");
  await command("Move the chart here");
  await frame();
  check("Move the chart here moves the last", lastChart().getAttribute("style") !== before, true);
  check("and says where", byId("message").textContent.includes("D10"), true);

  // Taking hold of a chart (ui_web/src/sheet/grab.rs, doc/chart-handling.md).
  const charts = () => document.querySelectorAll("#charts .chart");
  const handles = () => document.querySelectorAll("#charts .chart-handle");
  const mouse = (target, type, x = 0, y = 0, extra = {}) =>
    target.dispatchEvent(
      new dom.window.MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, ...extra })
    );
  const first = () => charts()[0];
  check("an unselected chart shows no handles", handles().length, 0);
  mouse(first().querySelector("svg") || first(), "mousedown", 100, 100);
  mouse(dom.window, "mouseup", 100, 100);
  await frame();
  check("a click selects it", first().classList.contains("selected"), true);
  check("and it wears eight handles", handles().length, 8);
  check("the keys are said", byId("message").textContent.includes("Delete"), true);

  // The south-east handle resizes it; nothing is written until the button comes up.
  const widthOf = () => parseFloat(first().style.width);
  const was = widthOf();
  const se = [...handles()].find((h) => h.getAttribute("data-grip") === "4");
  check("the corner handle shows a resize pointer", se.style.cursor, "nwse-resize");
  mouse(se, "mousedown", 200, 200);
  mouse(dom.window, "mousemove", 260, 230);
  check("the drag draws the new size", Math.round(widthOf() - was), 60);
  mouse(dom.window, "mouseup", 260, 230);
  await frame();
  check("the release writes it", Math.round(widthOf() - was), 60);
  check("and it is still selected", handles().length, 8);
  press("z", { ctrlKey: true });
  await frame();
  check("one Ctrl+Z undoes the resize", Math.round(widthOf() - was), 0);

  // Escape lets go; Delete on a selected chart deletes it, and Ctrl+Z brings it back.
  mouse(first(), "mousedown", 100, 100);
  mouse(dom.window, "mouseup", 100, 100);
  await frame();
  press("Escape");
  await frame();
  check("Escape lets go of it", handles().length, 0);
  mouse(first(), "mousedown", 100, 100);
  mouse(dom.window, "mouseup", 100, 100);
  await frame();
  press("Delete");
  await frame();
  check("Delete deletes the selected chart", charts().length, 1);
  check("and says how to get it back", byId("message").textContent.includes("Ctrl+Z"), true);
  press("z", { ctrlKey: true });
  await frame();
  check("Ctrl+Z brings it back", charts().length, 2);

  // A right click selects it and opens its own menu; Delete chart there deletes it.
  mouse(first(), "contextmenu", 120, 120);
  await frame();
  check("a right click opens the chart's menu", byId("context-menu").hidden, false);
  check("selecting the chart", first().classList.contains("selected"), true);
  const kindRow = (kind) => byId("context-menu").querySelector(`[data-command="chart.kind-${kind}"]`);
  check("the menu ticks the kind it is", kindRow("bar").getAttribute("aria-checked"), "true");
  check("and no other", kindRow("line").getAttribute("aria-checked"), "false");
  mouse(kindRow("line").querySelector("span"), "click");
  await frame();
  check("Line chart there turns it into a line", first().querySelectorAll("svg polyline").length > 0, true);
  check("and says so", byId("message").textContent.includes("line chart"), true);
  press("z", { ctrlKey: true });
  await frame();
  mouse(first(), "contextmenu", 120, 120);
  await frame();
  mouse(byId("context-menu").querySelector('[data-command="chart.delete"] span'), "click");
  await frame();
  check("Delete chart closes the menu", byId("context-menu").hidden, true);
  check("and deletes that chart", charts().length, 1);

  // A right click on the cells, a tab or the sum opens a menu of our own, never the browser's.
  const contextMenu = byId("context-menu");
  const menuRow = (id) => contextMenu.querySelector(`[data-command="${id}"]`);
  const rightClick = async (target, extra = {}) => {
    mouse(target, "mousedown", 10, 10, { button: 2, ...extra });
    const ours = !mouse(target, "contextmenu", 10, 10, { button: 2, ...extra });
    await frame();
    return ours;
  };
  const activeCell = () => document.querySelector("td.active");
  await goTo("A1:B2");
  check("a right click on the grid is ours", await rightClick(activeCell()), true);
  check("and opens a menu", contextMenu.hidden, false);
  check("keeping the selection it is in", byId("address").value.includes("A1:B2"), true);
  check("with the clipboard, the shortcut beside it", menuRow("edit.copy").textContent, "CopyCtrl+C");
  contextMenu.dispatchEvent(new dom.window.KeyboardEvent("keydown", { key: "End", bubbles: true, cancelable: true }));
  check("the arrows walk it", document.activeElement.dataset.command, "palette.open");
  contextMenu.dispatchEvent(new dom.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  check("Escape closes it", contextMenu.hidden, true);
  check("and gives the grid the keyboard back", document.activeElement.id, "grid");

  // Rows and columns: Insert in the tool row, the arrow on a header, and Alt+Shift with an arrow.
  await press_button("s-insert");
  check("Insert opens its menu", menuRow("edit.insert-rows-below").textContent, "Insert rows belowAlt+Shift+↓");
  await press_button("s-insert");
  check("and closes it again", contextMenu.hidden, true);
  mouse(document.querySelector("th.head.row .head-menu"), "mousedown");
  await frame();
  check("the arrow on a row's number opens the row's menu", menuRow("sheet.hide-rows") !== null, true);
  mouse(dom.window, "mouseup");
  await goTo("A1");
  await enter("first");
  await goTo("A1");
  press("ArrowDown", { altKey: true, shiftKey: true });
  await frame();
  check("Alt+Shift+Down inserts a row below and goes there", byId("address").value, "A2");
  press("ArrowUp", { altKey: true, shiftKey: true });
  await frame();
  await goTo("A1");
  press("ArrowUp", { altKey: true, shiftKey: true });
  await goTo("A2");
  check("Alt+Shift+Up inserts one above", shown(), "first");
  press("ArrowLeft", { altKey: true, shiftKey: true });
  await goTo("B2");
  check("Alt+Shift+Left a column to the left", shown(), "first");
  await goTo("A1");
  type("typed");
  await press_button("s-insert");
  menuRow("edit.insert-rows").click();
  await frame();
  await goTo("A2");
  check("inserting during an edit stores it first", shown(), "typed");
  for (let i = 0; i < 7; i += 1) press("z", { ctrlKey: true });
  await frame();

  await rightClick(document.querySelector("th.head.row"));
  check("a row's number offers its rows", menuRow("sheet.hide-rows") !== null && menuRow("sheet.hide-cols") === null, true);
  await rightClick(document.querySelector("th.head.col"));
  check("a column's letter its columns", menuRow("sheet.hide-cols") !== null && menuRow("sheet.hide-rows") === null, true);
  await rightClick(document.querySelector("button.tab"));
  check("a tab its sheet", menuRow("sheet.rename") !== null, true);
  await rightClick(byId("summary"));
  check("the sum writes totals", menuRow("edit.insert-sum") !== null, true);
  mouse(byId("surface"), "mousedown", 5, 5);
  check("a press elsewhere closes it", contextMenu.hidden, true);
  check("with Shift the browser's own opens", await rightClick(activeCell(), { shiftKey: true }), false);
  mouse(dom.window, "mouseup", 5, 5);

  await goTo("A1");
  press("F10", { shiftKey: true });
  mouse(byId("surface"), "contextmenu", 0, 0);
  check("Shift+F10 opens it on its first row", document.activeElement.closest("#context-menu") !== null, true);
  mouse(byId("surface"), "mousedown", 5, 5);
  mouse(dom.window, "mouseup", 5, 5);

  await openFile("filter.fods", FILTER);
  check("a fresh table has no filter button", document.querySelectorAll("button.filter-btn").length, 0);

  await goTo("A1:A4");
  press("l", { ctrlKey: true, shiftKey: true });
  await frame();
  check("Ctrl+Shift+L filters the selection", document.querySelectorAll("button.filter-btn").length, 1);

  document
    .querySelector("button.filter-btn")
    .dispatchEvent(new dom.window.MouseEvent("mousedown", { bubbles: true }));
  await frame();
  check("clicking it opens the popover", byId("filter-menu").hidden, false);
  check("offering every distinct value in the column", filterLabels(), ["Apple", "Banana"]);

  const [appleBox, bananaBox] = document.querySelectorAll("#filter-list input[type=checkbox]");
  check("every value starts ticked", [appleBox.checked, bananaBox.checked], [true, true]);
  check("with the keyboard in its search field", document.activeElement === byId("filter-search"), true);
  const searchFor = (text) => {
    byId("filter-search").value = text;
    byId("filter-search").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
  };
  searchFor("ban");
  check("typing narrows the list to what holds it", filterLabels(), ["Banana"]);
  searchFor("");
  check("and nothing typed is all of it again", filterLabels(), ["Apple", "Banana"]);
  searchFor("app");
  byId("filter-search").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true })
  );
  await frame();
  check("Enter applies what was found and closes the popover", byId("filter-menu").hidden, true);
  check(
    "and the button shows the field is filtered",
    document.querySelector("button.filter-btn").classList.contains("on"),
    true
  );

  await goTo("A3");
  check("the row Banana was on is hidden", rowStyle().includes("display:none"), true);

  // A header is a button for its whole track: a click on a column's letter selects the column,
  // and on a row's number the row.
  document
    .querySelector("th.head.col")
    .dispatchEvent(new dom.window.MouseEvent("mousedown", { bubbles: true }));
  await frame();
  check("clicking a column header selects the whole column", byId("address").value, "A1:A1048576");
  check("and stays at the top of it", document.querySelector("th.head.row").textContent, "1");

  // Dragging selects: a range of cells, every row number beside it lit, and along a header band
  // whole columns or rows.
  const lit = (band) =>
    [...document.querySelectorAll(`th.head.${band}.current`)].map((h) => h.textContent);
  const dragged = async (from, to) => {
    mouse(document.querySelector(from), "mousedown");
    mouse(document.querySelector(to), "mousemove");
    mouse(dom.window, "mouseup");
    await frame();
    return byId("address").value;
  };
  // jsdom lays nothing out, so the grid is told it has room for more than one cell.
  const room = (width, height) => {
    Object.defineProperty(byId("surface"), "clientWidth", { value: width, configurable: true });
    Object.defineProperty(byId("surface"), "clientHeight", { value: height, configurable: true });
  };
  room(800, 400);
  await goTo("A1");
  const at = (row, col) => `td.cell[data-row="${row}"][data-col="${col}"]`;
  check("dragging over cells selects the range", await dragged(at(1, 1), at(3, 2)), "B2:C4");
  check("with each of its rows lit", lit("row"), ["2", "3", "4"]);
  check("and each of its columns", lit("col"), ["B", "C"]);
  check("dragging along the letters selects columns",
        await dragged('th.head.col[data-col="1"]', 'th.head.col[data-col="2"]'), "B1:C1048576");
  check("dragging down the numbers selects rows",
        await dragged('th.head.row[data-row="1"]', at(2, 1)), "A2:XFD3");
  delete byId("surface").clientWidth;
  delete byId("surface").clientHeight;
  await goTo("A2");
  check("an Apple row still shows", shown(), "Apple");
  check("with no display:none of its own", rowStyle().includes("display:none"), false);

  await command("Filter rows");
  check("running the command again clears the filter", document.querySelectorAll("button.filter-btn").length, 0);
  await goTo("A3");
  check("and the Banana row shows again", shown(), "Banana");

  // Numbers are kept by a comparison, typed into the same field.
  const numbered = FILTER.replace(/"string"><text:p>Apple/g, '"float" office:value="5"><text:p>5').replace(
    '"string"><text:p>Banana',
    '"float" office:value="20"><text:p>20'
  );
  await openFile("numbers.fods", numbered);
  await goTo("A1:A4");
  press("l", { ctrlKey: true, shiftKey: true });
  await frame();
  const openList = async () => {
    document
      .querySelector("button.filter-btn")
      .dispatchEvent(new dom.window.MouseEvent("mousedown", { bubbles: true }));
    await frame();
  };
  await openList();
  check("a column of numbers says a comparison can be typed", byId("filter-search").placeholder, "Search, or > 5000");
  searchFor("> 5");
  check("which lists what it keeps", filterLabels(), ["20"]);
  press_button("filter-apply");
  await frame();
  await goTo("A2");
  check("and hides the rest", rowStyle().includes("display:none"), true);
  await goTo("A1");
  await openList();
  check("and stands there the next time", byId("filter-search").value, "> 5");
  press_button("filter-clear");
  await goTo("A2");
  check("until it is cleared", rowStyle().includes("display:none"), false);

  // --- the document pane, again ---------------------------------------------
  await openFile("rich.fodt", RICH);
  check("a bold run is drawn bold", document.querySelectorAll("#flow .run.b").length > 0, true);
  check("and a Title has its own class", document.querySelectorAll("#flow .block.title").length, 1);

  // Selection: Shift+arrow extends it, and what is selected can be formatted.
  pressInDoc("ArrowDown");
  pressInDoc("Home");
  for (let i = 0; i < 5; i += 1) pressInDoc("ArrowRight", { shiftKey: true });
  await frame();
  check("Shift+arrow selects", document.querySelectorAll("#flow .sel").length > 0, true);
  const selected = clipboardEvent("copy");
  check("and the selection is what gets copied", selected.store, "Plain");
  check("as text alone, inside one paragraph", selected.types["text/html"], "");

  pressInDoc("u", { ctrlKey: true });
  await frame();
  check("Ctrl+U underlines the selection", document.querySelectorAll("#flow .run.u").length > 0, true);

  // Markdown-shaped typing, the same reading the terminal and the CLI do
  // (grind_text::markdown, one core call).
  pressInDoc("End");
  typeInDoc(" run `ls` now");
  await frame();
  check("typing markdown formats the span", blocks().some((b) => b.includes("run ls now")), true);
  check("and takes the markers out", blocks().every((b) => !b.includes("`")), true);
  check("the code run is drawn monospace",
        [...document.querySelectorAll("#flow .run")].some(
          (r) => (r.getAttribute("style") || "").includes("font-family:monospace")),
        true);

  pressInDoc("2", { ctrlKey: true });
  await frame();
  check("Ctrl+2 makes the block a heading", document.querySelectorAll("#flow .block.h2").length, 1);
  check("and the picker reports it", byId("t-block").value, "block.h2");

  // The palette's own outline: a heading is somewhere to go.
  palette("k", { ctrlKey: true });
  check("the palette offers the outline", paletteRows().some((row) => row.includes("A Heading")), true);
  palette("Escape");

  // The code view (doc/dsl.md §6): the document as its projection, the caret's own line
  // drawn as current, and clicking a line putting the caret in the block it projects.
  await command("source");
  const codeLines = () => [...document.querySelectorAll("#code .code-line")];
  check("the code view shows the projection", codeLines().length > 0, true);
  check("with the writer's own colours",
        document.querySelectorAll("#code .code-node").length > 0, true);
  check("and the caret's line is current",
        document.querySelectorAll("#code .code-line-current").length, 1);
  check("the document pane is off screen while it shows", byId("page").hidden, true);

  const firstLine = codeLines().find((line) => line.textContent.includes("h 1"))
    || codeLines().find((line) => line.querySelector(".code-node"));
  firstLine.querySelector(".code-node").dispatchEvent(
    new dom.window.MouseEvent("click", { bubbles: true })
  );
  await frame();
  check("clicking a line makes it the current one",
        document.querySelector("#code .code-line-current"), firstLine);

  await command("source");
  check("running it again puts the document back", byId("code").hidden, true);
  check("and the pane is showing", byId("page").hidden, false);

  // The problems pane (doc/dsl.md §4.3): `grind lint`'s findings, and a row that goes
  // where it points. This document is a text one, so the rules that can fire are the word
  // processor's — what is checked here is the pane, not which rule spoke.
  await command("Check the document");
  check("the problems pane opens", byId("problems").hidden, false);
  check("the document pane is off screen while it shows", byId("page").hidden, true);
  check("and it says what it found", byId("problems").textContent.length > 0, true);

  const problem = document.querySelector("#problems .problem");
  if (problem) {
    problem.dispatchEvent(new dom.window.MouseEvent("click", { bubbles: true }));
    await frame();
    check("clicking a finding puts the document back", byId("problems").hidden, true);
  } else {
    await command("Check the document");
    check("running it again puts the document back", byId("problems").hidden, true);
  }
  check("and the pane is showing", byId("page").hidden, false);

  // A repaint that changes nothing must still be safe — a resize borrows the same
  // message it writes back.
  const message = byId("message").textContent;
  dom.window.dispatchEvent(new dom.window.Event("resize"));
  await frame();
  check("a resize repaints and keeps the message", byId("message").textContent, message);

  // Alt text (grind_text::picture): a picture with none wears a chip asking for it, the chip
  // opens the dialog on that picture, and Save writes `svg:title` — which the page then uses
  // as the picture's own `alt`. jsdom has no modal dialogs, so `showModal` and `close` are the
  // two halves of one stand-in, `close` firing the event the page listens for.
  dom.window.HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  dom.window.HTMLDialogElement.prototype.close = function (value) {
    if (value !== undefined) this.returnValue = value;
    this.open = false;
    this.dispatchEvent(new dom.window.Event("close"));
  };
  await openFile("picture.fodt", fs.readFileSync(path.join(here, "../text/tests/data/picture.fodt")));
  const chip = () => document.querySelector("#flow .alt-badge");
  check("a picture with no alt text asks for it", chip()?.textContent, "+ Alt text");
  chip().dispatchEvent(new dom.window.MouseEvent("mousedown", { bubbles: true, cancelable: true }));
  check("its chip opens the alt text dialog", byId("alt").open, true);
  check("advising before a word is typed", byId("alt-advice").textContent.length > 0, true);
  byId("alt-title").value = "Image of a heron";
  byId("alt-title").dispatchEvent(new dom.window.Event("input"));
  check("and advising as it is typed", byId("alt-advice").textContent.includes("screen reader"), true);
  byId("alt-cancel").click();
  await frame();
  check("Cancel closes it", byId("alt").open, false);
  check("and writes nothing", document.querySelector("#flow img.picture").getAttribute("alt"), "");
  chip().dispatchEvent(new dom.window.MouseEvent("mousedown", { bubbles: true, cancelable: true }));
  byId("alt-title").value = "  A grey heron in the reeds ";
  byId("alt-description").value = "Standing on one leg.";
  byId("alt").close("save");
  await frame();
  check("Save gives the picture its alt text", document.querySelector("#flow img.picture").getAttribute("alt"), "A grey heron in the reeds");
  check("and the chip goes quiet", chip().textContent, "ALT");
  chip().dispatchEvent(new dom.window.MouseEvent("mousedown", { bubbles: true, cancelable: true }));
  check("reopening shows what it says", [byId("alt-title").value, byId("alt-description").value], ["A grey heron in the reeds", "Standing on one leg."]);
  byId("alt").close("cancel");
  await command("Alt text for the picture");
  check("the palette reaches it from beside the picture too", byId("alt").open, true);
  byId("alt").close("cancel");

  // Document properties: the editable ones are fields, and Save sets what changed.
  await command("Document properties");
  check("Document properties opens its dialog", byId("properties").open, true);
  check("with the title as a field", byId("property-0").value, "");
  byId("property-0").value = "Heron notes";
  byId("properties").close("save");
  await frame();
  await command("Document properties");
  check("Save sets the title", byId("property-0").value, "Heron notes");
  byId("property-0").value = "Not this";
  byId("properties").close("cancel");
  await command("Document properties");
  check("and Cancel sets nothing", byId("property-0").value, "Heron notes");
  byId("properties").close("cancel");

  // A table column's edge: the pointer says it can be dragged, a line follows the drag, and
  // letting go sets the width, which one undo takes back.
  const table = `<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text><table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row></table:table><text:p>after</text:p></office:text></office:body></office:document>`;
  await openFile("table.fodt", Buffer.from(table));
  const point = (target, type, x, y) => target.dispatchEvent(
    new dom.window.MouseEvent(type, { bubbles: true, cancelable: true, detail: 1, clientX: x, clientY: y })
  );
  const flow = byId("flow");
  const edge = (y) => {
    for (let x = 0; x < 1200; x += 3) {
      point(flow, "mousemove", x, y);
      if (flow.style.cursor === "col-resize") return x;
    }
    return null;
  };
  const down = [...Array(60).keys()].map((n) => 60 + 3 * n).find((y) => edge(y) !== null);
  const across = edge(down);
  check("the pointer shows where a column can be dragged", across !== null, true);
  point(flow, "mousedown", across, down);
  point(flow, "mousemove", across + 90, down);
  check("a line follows the drag", byId("column-edge") !== null, true);
  point(flow, "mouseup", across + 90, down);
  await frame();
  await frame();
  check("and goes when the button does", byId("column-edge"), null);
  check("the column is wider by as much", Math.abs(edge(down) - across - 90) <= 3, true);
  await command("Undo");
  await frame();
  check("and one undo takes it back", edge(down), across);

  // The two cells selected and made one: no column's edge is left in the row.
  point(flow, "mousedown", across - 60, down);
  point(flow, "mouseup", across - 60, down);
  pressInDoc("Home");
  pressInDoc("ArrowRight", { shiftKey: true });
  pressInDoc("ArrowRight", { shiftKey: true });
  await command("Merge the selected cells");
  await frame();
  await frame();
  check("the selected cells merge into one", edge(down), null);
  await command("Unmerge the cells here");
  await frame();
  await frame();
  check("and are two again", edge(down), across);

  // A column on the left makes three of the two, all narrower, and a deletion makes them two.
  await command("Insert table columns left");
  await frame();
  await frame();
  check("a new column makes the others narrower", edge(down) < across, true);
  await command("Delete table columns");
  await frame();
  await frame();
  check("and goes again", edge(down), across);

  // Starting a new document from a pane that already has one, and going back to the
  // welcome pane — the two halves of "the choice is reachable, not only initial".
  await command("New spreadsheet");
  check("a new spreadsheet replaces the document", byId("surface").hidden, false);
  check("and it is empty", document.querySelectorAll("td.cell.filled").length, 0);
  check("with nothing to undo across the boundary", byId("undo").disabled, true);
  check("named after its kind", byId("name").textContent, "untitled.fods");
  const kept = dom.window.localStorage.getItem("grind.settings");
  await command("Preferences");
  check("Preferences opens its dialog", byId("preferences").open, true);
  const formChoice = () => [...document.querySelectorAll("#preferences select")]
    .find((select) => [...select.options].some((option) => option.value === "package"));
  check("the document form is a choice there, flat unless chosen", formChoice().value, "flat");
  formChoice().value = "package";
  byId("preferences").close("save");
  await frame();
  check("and Save remembers it",
    (dom.window.localStorage.getItem("grind.settings") || "").includes("document-form package"), true);
  await command("Languages…");
  const titles = [...document.querySelectorAll("#preferences h3")].map((title) => title.textContent);
  check("Languages… opens Preferences, with what menus and messages speak apart from what is checked",
    ["Menus and messages", "Spelling", "Grammar"].every((title) => titles.includes(title)), true);
  const languageChoice = [...document.querySelectorAll("#preferences select")]
    .find((select) => select.options[0].value === "");
  check("at the interface's language", document.activeElement === languageChoice, true);
  check("which is the system's unless chosen",
    [...languageChoice.options].map((option) => option.value).join(), ",en,de");
  check("and nobody has chosen one", languageChoice.value, "");
  formChoice().value = "flat";
  byId("preferences").close("cancel");
  await frame();
  check("while Cancel changes nothing",
    dom.window.localStorage.getItem("grind.settings").includes("document-form package"), true);
  await command("New spreadsheet");
  check("and the form the setting chooses", byId("name").textContent, "untitled.ods");
  if (kept === null) dom.window.localStorage.removeItem("grind.settings");
  else dom.window.localStorage.setItem("grind.settings", kept);
  await command("New spreadsheet");
  check("flat again without it", byId("name").textContent, "untitled.fods");

  // The tape (doc/calc.md): a notebook of rows typed in place, Enter for the next, names
  // completed and coloured, undone, and opened as a spreadsheet one row each.
  check("the bar offers the scratch calculator over a grid", byId("tape-button").hidden, false);
  await press_button("tape-button");
  check("its button opens the tape", byId("tape").open, true);
  const tapeRows = () => [...document.querySelectorAll("#tape-lines .tape-text")];
  const tapeKey = (input, key) =>
    input.dispatchEvent(new dom.window.KeyboardEvent("keydown", { key, bubbles: true }));
  const tapeEdit = (text) => {
    const input = document.activeElement;
    input.value = text;
    input.setSelectionRange(text.length, text.length);
    input.dispatchEvent(new dom.window.Event("input", { bubbles: true }));
    return input;
  };
  const tapeType = (text, key = "Enter") => tapeKey(tapeEdit(text), key);
  const tapeValues = () =>
    [...document.querySelectorAll("#tape-lines li:not(.blank) .tape-value")].map((v) => v.textContent);
  check("the caret starts in the blank row", document.activeElement === tapeRows()[0], true);
  tapeType("vat = 0.19");
  tapeType("1200 * (1 + vat)");
  check("each line shows its value", tapeValues(), ["0.19", "1428"]);
  check("and Enter leaves the caret in a new blank row", document.activeElement === tapeRows()[2], true);
  const typing = tapeEdit("2 * va");
  check("a word offers the tape's names first", byId("tape-assist").textContent.startsWith("vat"), true);
  check("with the line and value", byId("tape-assist").textContent.includes("#1 = 0.19"), true);
  tapeKey(typing, "Tab");
  check("Tab takes the offer", typing.value, "2 * vat");
  check("and the name is coloured as one the tape has",
    typing.closest("li").querySelector(".ink-name")?.textContent, "vat");
  tapeEdit("2 * fo");
  check("but not the word still being typed", typing.closest("li").querySelector(".ink-unknown"), null);
  tapeEdit("nope * 2");
  check("a name no line has is marked", typing.closest("li").querySelector(".ink-unknown")?.textContent, "nope");
  tapeType("1 +");
  check("a line that does not read is not added", tapeValues().length, 2);
  check("and keeps the caret to be fixed", [document.activeElement === typing, typing.value], [true, "1 +"]);
  check("saying why", byId("tape-note").textContent.length > 0, true);
  tapeType("", "Backspace");
  check("Backspace in an empty row goes up a line", document.activeElement === tapeRows()[1], true);
  tapeKey(document.activeElement, "ArrowUp");
  check("and so does the up arrow", document.activeElement === tapeRows()[0], true);
  byId("tape-undo").click();
  check("undo takes a line away", tapeValues(), ["0.19"]);
  byId("tape-redo").click();
  check("and redo brings it back", tapeValues(), ["0.19", "1428"]);
  const tapeFirst = tapeRows()[0];
  tapeFirst.value = "vat = 0.07";
  tapeFirst.dispatchEvent(new dom.window.Event("change", { bubbles: true }));
  check("editing a line in place recomputes what reads it", tapeValues(), ["0.07", "1284"]);
  tapeFirst.focus();
  tapeKey(tapeFirst, "Enter");
  check("Enter on a line opens a row under it", tapeRows().length, 4);
  tapeType("5");
  check("which becomes a line there", tapeValues(), ["0.07", "5", "1284"]);
  byId("tape-undo").click();
  check("and undo takes it back", tapeValues(), ["0.07", "1284"]);
  await press_button("tape-load");
  check("Open saved tape asks for a spreadsheet", byId("file-input").accept, ".fods,.ods,.grind");
  const savedTape = fs.readFileSync(path.join(here, "../examples/tapes/recipe.fods"));
  Object.defineProperty(byId("file-input"), "files", {
    value: [new File([savedTape], "recipe.fods", { type: "text/xml" })],
    configurable: true,
  });
  byId("file-input").dispatchEvent(new dom.window.Event("change", { bubbles: true }));
  await frame();
  await frame();
  check("a saved tape opens over this one", tapeValues().slice(0, 3), ["4", "10", "2.5"]);
  byId("tape-undo").click();
  check("and undo brings this one back", tapeValues(), ["0.07", "1284"]);
  byId("tape-close").click();
  await command("Scratch calculator");
  check("closing keeps the tape", tapeValues(), ["0.07", "1284"]);
  await press_button("tape-open");
  check("Open as spreadsheet closes the tape", byId("tape").open, false);
  check("and puts its lines in the grid, a name in A", shown(), "vat");
  press("ArrowRight");
  await frame();
  check("its number in B", shown(), "0.07");
  press("ArrowDown");
  await frame();
  check("and a formula that reads the name", [shown(), byId("formula").value], ["1284", "=1200*(1+vat)"]);
  check("named for the tape", byId("name").textContent, "tape.fods");

  // Enter, Tab and Escape, each sent to whatever holds the keyboard (`keyboard`): they leave a
  // cell whether or not it is being edited, and never open one.
  await command("New spreadsheet");
  const where = () => [byId("address").value, document.activeElement.id];
  await keyboard("Tab");
  check("Tab on a cell moves right", where(), ["B1", "grid"]);
  await keyboard("Shift+Tab");
  check("Shift+Tab back", where(), ["A1", "grid"]);
  await keyboard("Enter");
  check("Enter on a cell moves down", where(), ["A2", "grid"]);
  await keyboard("Shift+Enter");
  check("Shift+Enter up", where(), ["A1", "grid"]);
  await keyboard("Escape");
  check("Escape on a cell does nothing", where(), ["A1", "grid"]);

  await keyboard("a", "b", "Tab", "1", "Tab", "Tab", "2", "Enter");
  check("Enter after a run of Tabs starts the next row", where(), ["A2", "grid"]);
  await keyboard("c", "ArrowLeft", "Escape");
  check("Escape drops what was typed", [...where(), shown()], ["A2", "grid", ""]);
  await keyboard("ArrowRight", "Enter");
  check("an arrow ends the run", where(), ["B3", "grid"]);
  await goTo("B1");
  check("each Tab stored its cell", shown(), "1");
  await goTo("D1");
  check("the last one too", shown(), "2");
  await goTo("A1");
  await keyboard("F2", "c", "Enter");
  check("Enter stores an edit F2 opened", where(), ["A2", "grid"]);

  // The formula bar clicked into: its keys are the cell's text, not the grid's.
  await goTo("A1");
  byId("formula").focus();
  byId("formula").setSelectionRange(3, 3);
  await keyboard("d");
  check("typing in the bar adds to the cell", byId("formula").value, "abcd");
  await keyboard("Escape");
  check("Escape there drops it", [...where(), shown()], ["A1", "grid", "abc"]);
  byId("formula").focus();
  byId("formula").setSelectionRange(3, 3);
  await keyboard("d", "Enter");
  check("Enter there stores it and moves down", where(), ["A2", "grid"]);
  byId("formula").focus();
  await keyboard("Tab");
  check("Tab there moves right", where(), ["B2", "grid"]);
  byId("formula").focus();
  await press_button("s-bold");
  await keyboard("Enter");
  check("a button pressed from the bar gives the grid its keys back", where(), ["B3", "grid"]);
  await goTo("A1");
  check("and the bar's entry is stored", shown(), "abcd");

  // The address box: what it says is selected, so an address typed replaces it.
  byId("address").focus();
  await keyboard("C", "3", "Enter");
  check("an address typed is gone to", where(), ["C3", "grid"]);
  byId("address").focus();
  await keyboard("9", "Escape");
  check("Escape puts the address back", where(), ["C3", "grid"]);
  await keyboard("x");
  byId("address").focus();
  await keyboard("E", "5", "Enter");
  check("going elsewhere during an edit", [...where(), shown()], ["E5", "grid", ""]);
  await goTo("C3");
  check("stores it where it was typed", shown(), "x");
  await keyboard("=", "S", "U", "M", "(", "1");
  palette("k", { ctrlKey: true });
  palette("Escape");
  await frame();
  check("Escape closes the palette and goes back to the edit", where(), ["C3", "formula"]);
  await press_button("undo");
  check("a formula that will not parse stays open", [document.activeElement.id, byId("formula").value], ["formula", "=SUM(1"]);
  await keyboard("Escape", "Escape");
  check("until Escape drops it", [...where(), shown()], ["C3", "grid", "x"]);
  byId("formula").focus();
  byId("formula").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true, cancelable: true })
  );
  check("an input method's Enter is its own", document.activeElement.id, "formula");
  await keyboard("Escape");

  // What a screen reader is given: the table is the grid, and says which cell the keys are at.
  await command("New spreadsheet");
  for (const line of [["Item", "Amount"], ["Rent", "900"], ["Food", "=B2/2"]]) {
    await keyboard(...line[0], "Tab", ...line[1], "Enter");
  }
  // Room for more than the active cell, which jsdom lays nothing out for.
  for (const side of ["clientWidth", "clientHeight"]) {
    Object.defineProperty(byId("surface"), side, { value: 600, configurable: true });
  }
  await goTo("B2");
  const grid = byId("grid");
  const followed = () => byId(grid.getAttribute("aria-activedescendant"));
  const aria = (element, ...names) => names.map((name) => element.getAttribute(`aria-${name}`));
  check("the sheet is a grid by its name", [grid.getAttribute("role"), ...aria(grid, "label", "multiselectable")],
    ["grid", "Sheet1", "true"]);
  check("which says where the keys are", [followed().id, followed().textContent, ...aria(followed().closest("tr"), "rowindex"), ...aria(followed(), "colindex", "selected")],
    ["cell-B2", "900", "2", "2", "true"]);
  check("a column is called after its heading", aria(document.querySelector('th[data-col="1"]'), "label"), ["B, Amount"]);
  await keyboard("Shift+ArrowDown");
  check("a move is followed, and what is selected is said",
    [followed().id, ...["B2", "B3", "B4"].map((cell) => aria(byId(`cell-${cell}`), "selected")[0])],
    ["cell-B3", "true", "true", "false"]);
  check("and a cell a formula made says so", aria(followed(), "description"), ["formula"]);
  check("the sheet shown is the current tab", aria(document.querySelector("#tabs .current"), "current"), ["true"]);
  delete byId("surface").clientWidth;
  delete byId("surface").clientHeight;

  await command("New text document");
  check("and a new text document replaces that", byId("page").hidden, false);
  check("with the grid away", byId("surface").hidden, true);
  check("named after its own kind", byId("name").textContent, "untitled.fodt");

  // A new document is one empty paragraph rather than zero blocks, because a caret lives *in*
  // a block — with none, the first keystroke fails with `no block p1`, which is what it used
  // to do in every shell.
  check("a new document has a paragraph to type into", blocks().length, 1);
  typeInDoc("hi");
  await frame();
  check("and typing into it reaches the core", blocks(), ["hi"]);
  await keyboard("Enter", "a", "Tab", "b", "Escape", "c");
  check("Enter starts a paragraph, Tab types one, Escape nothing", blocks(), ["hi", "a\tbc"]);
  await keyboard("Enter", "-", " ", "x", "Enter", "Tab", "y", "Shift+Tab", "Enter", "Enter", "z");
  check("in a list Tab nests and Enter on an empty item leaves it", blocks(), ["hi", "a\tbc", "x", "y", "z"]);
  for (let i = 0; i < 20 && blocks().length > 1; i += 1) {
    pressInDoc("z", { ctrlKey: true });
    await frame();
  }
  check("and Undo takes it all back", blocks(), ["hi"]);
  pressInDoc("End");
  clipboardEvent("paste", "Region\tUnits", "<table><tr><th>Region</th><th>Units</th></tr></table>");
  await frame();
  check("an HTML table pastes into text as a table", blocks(), ["hi", "Region", "Units"]);

  // --- a document without paper (doc/page-model.md §2.5) -----------------------------------
  const column = () => byId("flow").classList.contains("column");
  const offered = (query) => {
    palette("k", { ctrlKey: true });
    paletteType(query);
    const rows = paletteRows();
    byId("palette-input").dispatchEvent(
      new dom.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    return rows.some((row) => row.includes("Page setup"));
  };
  check("an OpenDocument text is pages", [column(), offered("page setup")], [false, true]);
  check("and says which one the caret is on", byId("summary").textContent.startsWith("Page 1 of"), true);
  await openFile("notes.md", "# Title\n\nOne paragraph.\n");
  check("a Markdown document is one column", [blocks(), column()], [["Title", "One paragraph."], true]);
  check("on no page", byId("summary").textContent.includes("Page 1"), false);
  check("and offers no page setup", offered("page setup"), false);

  // --- spelling (doc/spelling.md) --------------------------------------------------------
  //
  // The dictionary is fetched when a document arrives with spelling on, so the underline comes
  // a moment after the text does.
  const settle = async () => {
    await new Promise((resolve) => setTimeout(resolve, 600));
    await frame();
    await frame();
  };
  const wrong = () => [...document.querySelectorAll("#flow .wrong")].map((el) => el.textContent);
  await openFile("misspelt.fodt", FODT.replace("One paragraph.", "We recieve your letter."));
  await settle();
  check("a misspelt word is underlined once its dictionary has arrived", wrong(), ["recieve"]);
  check("and the line reads as it did", blocks(), ["Title", "We recieve your letter."]);

  // Moving the caret into the word offers what it might have been, in the palette.
  pressInDoc("ArrowDown");
  for (let i = 0; i < 6; i++) pressInDoc("ArrowRight");
  palette("k", { ctrlKey: true });
  check("the palette offers a correction for the word at the caret",
    paletteRows().some((row) => row.includes("receive")), true);
  paletteType("receive");
  paletteEnter();
  await frame();
  check("picking it corrects the word", blocks(), ["Title", "We receive your letter."]);
  await settle();
  check("and nothing is underlined any more", wrong(), []);

  // A language is chosen from the palette, remembered, and its dictionary fetched.
  await command("Spelling: Deutsch");
  await settle();
  check("a language is remembered for this kind of document",
    dom.window.localStorage.getItem("grind.settings").includes("spelling {\n    text de-DE\n}\n"), true);
  check("and German does not know English words", wrong().length > 0, true);
  await command("Spelling: off");
  await settle();
  check("off underlines nothing", wrong(), []);
  check("and is remembered", dom.window.localStorage.getItem("grind.settings").includes("text off"), true);
  await command("Spelling: all languages");
  await settle();
  check("all languages is a choice as well", dom.window.localStorage.getItem("grind.settings").includes("text auto"), true);

  // --- grammar (doc/grammar.md) ---------------------------------------------------------
  //
  // The built-in checker underlines in blue, steps to a finding, fixes it from the palette, and
  // its switch is remembered for this browser.
  const flagged = () => [...document.querySelectorAll("#flow .gram")].map((el) => el.textContent);
  await openFile("grammar.fodt", FODT.replace("One paragraph.", "We saw the the cat on the mat."));
  await settle();
  check("a grammar finding is underlined", flagged(), [" the"]);
  await command("Go to the next grammar finding");
  check("the next finding is gone to and said", byId("message").textContent.includes("twice"), true);
  palette("k", { ctrlKey: true });
  check("the palette offers its fix", paletteRows().some((row) => row.includes("Remove")), true);
  paletteType("remove");
  paletteEnter();
  await frame();
  check("picking it fixes it", blocks(), ["Title", "We saw the cat on the mat."]);
  check("and nothing is flagged", flagged(), []);
  await command("Grammar: off");
  check("the switch is remembered",
    dom.window.localStorage.getItem("grind.settings").includes("check off"), true);
  await command("Grammar: check");

  // Focus mode: the bars go, and come back as they were.
  await command("Focus mode");
  check("focus mode hides the bars", document.body.classList.contains("focus"), true);
  check("and keeps the page", byId("page").hidden, false);
  await command("Focus mode");
  check("a second time brings them back", document.body.classList.contains("focus"), false);

  // A dropped file: a picture goes into the text document, a stranger is refused in words, and
  // a document opens (grind_open::dropped).
  const drop = async (name, content) => {
    const event = new dom.window.Event("drop", { bubbles: true, cancelable: true });
    const file = new File([content], name);
    Object.defineProperty(event, "dataTransfer", { value: { files: [file] } });
    document.dispatchEvent(event);
    for (let i = 0; i < 4; i += 1) await frame();
  };
  const pictures = () => document.querySelectorAll("#flow img.picture").length;
  const picturesBefore = pictures();
  await drop("dot.png", Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
    "base64"));
  check("a dropped picture goes into the text", pictures(), picturesBefore + 1);
  await drop("notes.txt", "plain words");
  check("a dropped stranger is refused in words",
    byId("message").textContent, "notes.txt is neither a document grind opens nor a picture to put in this one.");
  await drop("dropped.fodt", FODT);
  check("a dropped document opens", blocks(), ["Title", "One paragraph."]);

  // A spreadsheet is checked the same way, in the text its cells hold.
  await openFile("misspelt.fods", FODS.replace("from a file", "recieve it"));
  await settle();
  check("a misspelt word in a cell is underlined",
    [...document.querySelectorAll("td.cell .wrong")].map((el) => el.textContent), ["recieve"]);
  await command("Go to the next misspelling");
  check("the next misspelling is found and its suggestions said",
    byId("message").textContent.startsWith("recieve \u2014") && byId("message").textContent.includes("receive"), true);
  palette("k", { ctrlKey: true });
  paletteType("receive");
  check("the palette offers a correction for the cell's word",
    paletteRows().some((row) => row.includes("with \u201creceive\u201d")), true);
  paletteEnter();
  await settle();
  check("picking it corrects the cell", shown(), "receive it");
  check("and nothing in it is underlined any more", document.querySelectorAll("td.cell .wrong").length, 0);

  await press_button("close");
  check("closing a document brings the welcome pane back", byId("welcome").hidden, false);
  check("with the document pane away", byId("page").hidden, true);
  // The documents opened here are kept in the browser, newest first, each a button.
  const recent = () => [...document.querySelectorAll("#welcome-recent-list button")].map((b) => b.textContent);
  check("it lists the recent documents", recent()[0], "misspelt.fods");
  check("under its heading", byId("welcome-recent").hidden, false);
  document.querySelector("#welcome-recent-list button").click();
  await settle();
  check("and a recent one opens from its copy", byId("surface").hidden, false);
  check("under its own name", byId("name").textContent, "misspelt.fods");
  await command("Forget the recent documents");
  await command("Close document");
  check("forgetting empties the list", byId("welcome-recent").hidden, true);
  document.querySelector("#welcome-starters-list button").click();
  await settle();
  check("a starter opens as a new document", byId("surface").hidden, false);
  check("named after it", byId("name").textContent, "Budget.fods");
  await goTo("B19");
  check("with its formulas calculated", shown().replace(",", "").includes("535"), true);

  // The print module (doc/pdf-export.md): the page loads it on first use and hands it the
  // document as flat ODF bytes and the fonts it fetched, so that is exactly what is done here —
  // a real Writer document in, a PDF and the preview's pages out.
  const root = path.join(here, "..");
  const writer = fs.readFileSync(path.join(root, "text/tests/data/numbered-list.fodt"));
  const fonts = fs
    .readdirSync(path.join(root, "print/fonts"))
    .filter((name) => name.endsWith(".ttf"))
    .map((name) => new Uint8Array(fs.readFileSync(path.join(root, "print/fonts", name))));
  const printed = print.export_pdf(new Uint8Array(writer), "numbered-list", 0, fonts);
  check("the print module writes a PDF", String.fromCharCode(...printed.pdf.slice(0, 5)), "%PDF-");
  check("and says what it did", printed.summary, "1 page, A4.");
  const sheets = print.preview(new Uint8Array(writer), fonts, 0.25);
  check("its preview is the pages", sheets.length, 1);
  check("at the scale asked for", [sheets[0].width, sheets[0].height], [148, 210]);

  const book = new Uint8Array(fs.readFileSync(path.join(root, "examples/loc/loc.fods")));
  const bookPdf = print.export_pdf(book, "loc", 0, fonts);
  check("a spreadsheet is a PDF too", String.fromCharCode(...bookPdf.pdf.slice(0, 5)), "%PDF-");
  check("and is previewed", print.preview(book, fonts, 0.25).length > 0, true);

  // A chart as a picture, from the same module (doc/chart-format.md, Export).
  const charted = fs.readFileSync(path.join(root, "examples/loc/loc.fods"));
  const picture = print.export_chart(new Uint8Array(charted), 0, 0, "svg", fonts);
  check("a chart is saved as an SVG", String.fromCharCode(...picture.bytes.slice(0, 4)), "<svg");
  const png = print.export_chart(new Uint8Array(charted), 0, 0, "png", fonts);
  check("and as a PNG", [...png.bytes.slice(1, 4)], [80, 78, 71]);

  // The page view (doc/page-model.md PM7): the text pane's pages, kept typeset in the print
  // module and asked about in the strip's CSS pixels. A click where the caret is drawn is that
  // caret.
  const pages = new print.Pages(fonts);
  const damaged = pages.set(new Uint8Array(writer));
  check("the page view sets every page", [...damaged], [0]);
  pages.place(96 / 72, 1000);
  check("and counts them", pages.count(), 1);
  const spot = pages.spot(1, 2);
  check("a caret is somewhere on its page", spot !== undefined && spot[0] > 0 && spot[1] > 0, true);
  check("and a click there is that caret", [...pages.hit(spot[0], spot[1] + spot[2] / 2)], [1, 2]);
  check("setting it again draws nothing", [...pages.set(new Uint8Array(writer))], []);

  console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
  process.exit(failures === 0 ? 0 : 1);
})();
