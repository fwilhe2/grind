// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

// The page must work with no server behind it, only files (doc/server.md §1). smoke.js drives
// the same module in detail; this runs **what is shipped**, fetched over HTTP from whatever
// serves it, and fails when the page asks for anything but its own files.
//
//   node ui_web/smoke-static.js ui_web/dist               # served from here, as plain files
//   node ui_web/smoke-static.js http://127.0.0.1:8080/    # a running grind-web-static

const fs = require("fs");
const http = require("http");
const os = require("os");
const path = require("path");
const { pathToFileURL } = require("url");
const threads = require("worker_threads");
const { JSDOM, VirtualConsole } = require("jsdom");

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };

// The least a web server can be: files, GET, and 404 for the rest.
const serve = (root) =>
  new Promise((resolve) => {
    const server = http.createServer((request, response) => {
      const name = new URL(request.url, "http://localhost").pathname.replace(/\/$/, "/index.html");
      const file = path.join(root, path.normalize(name));
      if (request.method !== "GET" || !fs.existsSync(file)) return response.writeHead(404).end();
      response.writeHead(200, { "Content-Type": TYPES[path.extname(file)] ?? "text/plain" });
      fs.createReadStream(file).pipe(response);
    });
    server.listen(0, "127.0.0.1", () => resolve(`http://127.0.0.1:${server.address().port}/`));
  });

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

(async () => {
  const where = process.argv[2];
  if (!where) throw new Error("usage: smoke-static.js <directory or URL>");
  const base = /^https?:/.test(where) ? new URL("./", where).href : await serve(where);
  const get = async (name) => {
    const reply = await fetch(new URL(name, base));
    if (!reply.ok) throw new Error(`${name}: ${reply.status}`);
    return { type: reply.headers.get("content-type"), bytes: Buffer.from(await reply.arrayBuffer()) };
  };

  // The shipped modules, imported from a copy because node imports no http: URL.
  const copy = fs.mkdtempSync(path.join(os.tmpdir(), "grind-static-"));
  process.on("exit", () => fs.rmSync(copy, { recursive: true, force: true }));
  const load = async (name) => {
    const glue = await get(`${name}.js`);
    check(`${name}.js is served as a script`, /javascript/.test(glue.type), true);
    const wasm = await get(`${name}_bg.wasm`);
    // Any other type and a browser refuses to compile it as it streams in.
    check(`${name}_bg.wasm is served as WebAssembly`, wasm.type, "application/wasm");
    const file = path.join(copy, `${name}.mjs`);
    fs.writeFileSync(file, glue.bytes);
    fs.writeFileSync(path.join(copy, `${name}_bg.wasm`), wasm.bytes);
    const module = await import(pathToFileURL(file));
    await module.default({ module_or_path: wasm.bytes });
    return module;
  };

  const html = (await get("")).bytes.toString("utf8");
  for (const [, name] of html.matchAll(/<link rel="stylesheet" href="([^"]+)"/g)) {
    check(`${name} is served`, (await get(name)).bytes.length > 0, true);
  }

  const virtualConsole = new VirtualConsole();
  virtualConsole.sendTo(console, { omitJSDOMErrors: true });
  virtualConsole.on("jsdomError", (error) => {
    if (!/not implemented/i.test(error.message)) console.error(error);
  });
  const dom = new JSDOM(html.replace(/<script type="module">[\s\S]*?<\/script>/, ""), {
    pretendToBeVisual: true,
    url: base,
    virtualConsole,
  });
  global.window = dom.window;
  for (const key of Object.getOwnPropertyNames(dom.window)) {
    if (key in global) continue;
    try {
      global[key] = dom.window[key];
    } catch {}
  }
  global.document = dom.window.document;

  const downloads = [];
  globalThis.URL.createObjectURL = (blob) => {
    downloads.push(blob);
    return "blob:smoke";
  };
  globalThis.URL.revokeObjectURL = () => {};
  dom.window.HTMLAnchorElement.prototype.click = function () {
    downloads.at(-1).name = this.download;
  };
  let picked = 0;
  dom.window.HTMLInputElement.prototype.click = function () {
    picked += 1;
  };
  dom.window.HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  dom.window.HTMLDialogElement.prototype.close = function (value) {
    if (value !== undefined) this.returnValue = value;
    this.open = false;
    this.dispatchEvent(new dom.window.Event("close"));
  };
  let agree = true;
  let asked = 0;
  dom.window.confirm = () => {
    asked += 1;
    return agree;
  };

  // Every request the page makes, and what came of it.
  const sent = [];
  const nodeFetch = globalThis.fetch;
  dom.window.fetch = async (url, init = {}) => {
    const full = new URL(String(url), base);
    const reply = await nodeFetch(full, init);
    sent.push({ method: init.method ?? "GET", url: full.href, status: reply.status });
    return reply;
  };
  // The page's worker on a thread of node's, which has none of a browser's names for it and
  // fetches no file.
  const workerFile = path.join(copy, "worker.mjs");
  const script = (await get("worker.js")).bytes.toString("utf8");
  fs.writeFileSync(workerFile, `
    import { parentPort } from "worker_threads";
    import { readFileSync } from "fs";
    globalThis.fetch = async (url) =>
      new Response(readFileSync(new URL(url)), { headers: { "Content-Type": "application/wasm" } });
    globalThis.postMessage = (data, transfer) => parentPort.postMessage(data, transfer);
    globalThis.onmessage = null;
    parentPort.on("message", (data) => globalThis.onmessage({ data }));
  ` + script.replace("./grind_web.js", "./grind_web.mjs"));
  let workers = 0;
  let answers = 0;
  globalThis.Worker = class {
    constructor(url) {
      workers += 1;
      check("the worker is the page's own", String(url), "worker.js");
      this.thread = new threads.Worker(workerFile);
      this.thread.on("message", (data) => {
        answers += data === null ? 0 : 1;
        this.onmessage?.(new MessageEvent("message", { data }));
      });
      this.thread.on("error", (error) => this.onerror?.(error));
    }
    postMessage(data) {
      this.thread.postMessage(data);
    }
    terminate() {
      this.thread.terminate();
    }
  };
  let print;
  dom.window.grindPrint = () => (print ??= load("grind_web_print"));
  await load("grind_web");

  const byId = (id) => document.getElementById(id);
  const frame = () => new Promise((resolve) => dom.window.requestAnimationFrame(resolve));
  const until = async (what, label) => {
    for (let n = 0; n < 400; n++) {
      if (what()) return;
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    check(`${label} (timed out)`, false, true);
  };
  const key = (target, name, modifiers = {}) =>
    target.dispatchEvent(
      new dom.window.KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true, ...modifiers })
    );
  const shown = () => document.querySelector("td.active").textContent;
  const rows = (query) => {
    key(document, "k", { ctrlKey: true });
    byId("palette-input").value = query;
    byId("palette-input").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
    return [...document.querySelectorAll("#palette-list li")].map((row) => row.textContent);
  };
  const command = async (query) => {
    rows(query);
    key(byId("palette-input"), "Enter");
    await frame();
  };
  const enter = async (text) => {
    key(byId("surface"), text[0]);
    byId("formula").value = text;
    byId("formula").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
    key(byId("surface"), "Enter");
    await frame();
  };

  // --- no server -----------------------------------------------------------
  await until(() => sent.length > 0, "the page probes for a server");
  await frame();
  check("the page asks once for a server", sent[0].url, new URL("api/v1/hello", base).href);
  check("and there is none", sent[0].status, 404);
  check("the welcome pane is up", byId("welcome").hidden, false);
  check("with nothing about a server", byId("welcome-server").hidden, true);
  check("and no complaint about it", byId("message").textContent, "");

  // --- a spreadsheet, made, calculated, saved and opened again --------------
  byId("welcome-sheet").click();
  await frame();
  check("a new spreadsheet opens", byId("surface").hidden, false);
  check("the palette has no server verbs", rows("on the server").length, 0);
  key(document, "Escape");
  await enter("21");
  await enter("=A1*2");
  key(byId("surface"), "ArrowUp");
  await frame();
  check("a formula calculates", shown(), "42");
  check("with nowhere to save, the button says Download",
    [byId("save").textContent, byId("doc-state").textContent], ["Download", "Not saved yet"]);
  check("and so does the palette", [rows("Save").includes("SaveDocumentCtrl+S"), rows("Download a copy")[0]],
    [false, "Download a copyDocumentCtrl+S"]);
  key(document, "Escape");
  byId("save").click();
  await frame();
  check("it downloads the document", downloads.map((d) => d.name), ["untitled.fods"]);
  const saved = Buffer.from(await downloads[0].arrayBuffer());
  check("of the document", saved.includes("[.A1]*2"), true);

  check("which says so", byId("doc-state").textContent, "Downloaded");
  byId("name").click();
  check("the name is where it is renamed", [byId("name-as").open, byId("name-as-name").value], [true, "untitled.fods"]);
  byId("name-as-name").value = "plan";
  byId("name-as-agree").click();
  await until(() => !byId("name-as").open, "the name is taken");
  check("keeping the kind of file it is", byId("name").textContent, "plan.fods");

  byId("close").click();
  await frame();
  check("a saved document closes without a question", [asked, byId("welcome").hidden], [0, false]);

  byId("open").click();
  check("Open… is the file picker at once", [picked, byId("open-from").open], [1, false]);
  const input = byId("file-input");
  const file = new dom.window.File([saved], "again.fods");
  // jsdom's File has no arrayBuffer.
  file.arrayBuffer = async () => saved.buffer.slice(saved.byteOffset, saved.byteOffset + saved.length);
  Object.defineProperty(input, "files", { value: [file], configurable: true });
  input.dispatchEvent(new dom.window.Event("change"));
  await until(() => byId("name").textContent === "again.fods", "the saved file opens again");
  key(byId("surface"), "ArrowDown");
  await frame();
  check("with its formula's value", shown(), "42");

  const leaving = () => !window.dispatchEvent(new dom.window.Event("beforeunload", { cancelable: true }));
  const type = (text) => {
    byId("formula").value = text;
    byId("formula").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
  };
  check("a file as it was opened is left without a question", leaving(), false);
  key(byId("surface"), "F2");
  check("and so is a cell opened and not touched", leaving(), false);
  type("=SUM(");
  check("a cell being typed is asked about", leaving(), true);
  agree = false;
  byId("close").click();
  await frame();
  check("and when its formula cannot be stored, by Close as well",
    [asked, byId("formula").value, byId("welcome").hidden], [1, "=SUM(", true]);
  key(byId("formula"), "Escape");
  check("until it is given up", leaving(), false);
  asked = 0;

  await enter("7");
  agree = false;
  byId("close").click();
  await frame();
  check("closing with unsaved changes asks, and No keeps it", [asked, byId("surface").hidden], [1, false]);
  agree = true;
  byId("close").click();
  await frame();
  check("and Yes closes it", byId("welcome").hidden, false);

  // --- a text document, on paper -------------------------------------------
  byId("welcome-text").click();
  await frame();
  check("a new text document opens", byId("page").hidden, false);
  byId("save-more").click();
  check("the menu beside Download has what can be done here",
    [...document.querySelectorAll("#save-menu button:not([hidden])")].map((b) => b.textContent.trim()),
    ["Export PDF…"]);
  document.querySelector('#save-menu [data-command="doc.export-pdf"]').click();
  await until(() => byId("pdf-options").open, "Export PDF asks what goes into it");
  byId("pdf-options").close("export");
  await until(() => downloads.length === 2, "the PDF is made");
  check("a PDF is made in the page", downloads[1]?.name, "untitled.pdf");
  check("of the fonts served beside it",
    sent.some((s) => s.url.startsWith(new URL("fonts/", base).href) && s.status === 200), true);

  // --- a tab that closed before its document was saved ----------------------
  // It leaves a draft behind; here another tab's, since this one is still open.
  byId("close").click();
  await frame();
  byId("welcome-sheet").click();
  await frame();
  await enter("=6*7");
  const storage = dom.window.localStorage;
  const drafts = () => Object.keys(storage).filter((name) => name.startsWith("grind.draft."));
  await until(() => drafts().length === 1, "an edit is kept as a draft");
  const draft = storage.getItem(drafts()[0]);
  byId("close").click();
  await frame();
  check("closing without saving lets go of it", drafts(), []);
  check("and nothing is offered", byId("welcome-drafts").hidden, true);

  storage.setItem("grind.draft.gone.1", draft);
  storage.setItem("grind.draft.gone.2", draft.replace("untitled.fods", "other.fods"));
  byId("welcome-sheet").click();
  await frame();
  byId("close").click();
  await until(() => !byId("welcome-drafts").hidden, "what a closed tab left is offered");
  const offers = () => [...document.querySelectorAll(".draft > :first-child")].map((b) => b.textContent);
  check("what a closed tab left is offered", offers().sort(), ["other.fodsjust now", "untitled.fodsjust now"]);
  document.querySelector('[data-discard="grind.draft.gone.2"]').click();
  await until(() => offers().length === 1, "a draft can be discarded");
  document.querySelector('[data-draft="grind.draft.gone.1"]').click();
  await frame();
  key(byId("surface"), "ArrowUp");
  await frame();
  check("a click goes on with it", [byId("surface").hidden, shown(), byId("doc-state").textContent],
    [false, "42", "Not saved yet"]);
  check("which is then this tab's draft", drafts().length === 1 && drafts()[0] !== "grind.draft.gone.1", true);
  byId("save").click();
  await frame();
  check("until it is saved", drafts(), []);
  downloads.pop();

  // --- a browser that can write files back ----------------------------------
  // Chrome and Edge hand the page a file it may write; these stand in for their dialogs.
  byId("close").click();
  await frame();
  const onDisk = (name, text) => ({
    name,
    kind: "file",
    text,
    modified: 1,
    async getFile() {
      const bytes = Buffer.from(this.text);
      return {
        name,
        lastModified: this.modified,
        arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length),
      };
    },
    async createWritable() {
      let next;
      return {
        write: async (bytes) => void (next = Buffer.from(bytes).toString()),
        close: async () => {
          this.text = next;
          this.modified += 1;
        },
        abort: async () => {},
      };
    },
  });
  const cancelled = async () => {
    throw new dom.window.DOMException("The user aborted a request.", "AbortError");
  };
  const book = onDisk("book.fods", saved.toString());
  dom.window.showOpenFilePicker = async () => [book];
  dom.window.showSaveFilePicker = cancelled;
  const told = () => [byId("name").textContent, byId("doc-state").textContent];
  picked = 0;
  byId("open").click();
  await until(() => byId("name").textContent === "book.fods", "a file opens from the browser's own dialog");
  check("there Save is Save", [byId("save").textContent, picked], ["Save", 0]);
  await enter("11");
  check("an edit is told beside the name", told(), ["book.fods", "Edited"]);
  byId("save").click();
  await until(() => byId("doc-state").textContent === "Saved to your computer", "the file is written back");
  check("into the same file", book.text.includes('office:value="11"'), true);
  check("and nothing was downloaded", downloads.length, 2);

  book.modified = 99;
  await enter("12");
  agree = false;
  asked = 0;
  byId("save").click();
  await until(() => byId("message").textContent === "book.fods is not saved", "a file another program changed");
  check("a file another program changed is asked about, and No leaves it",
    [asked, book.text.includes('office:value="12"')], [1, false]);
  agree = true;
  byId("save").click();
  await until(() => book.text.includes('office:value="12"'), "and Yes replaces it");

  await frame();
  byId("close").click();
  await frame();
  byId("welcome-text").click();
  await frame();
  byId("save").click();
  await frame();
  check("a new document asks where, and Cancel changes nothing", told(), ["untitled.fodt", ""]);
  const letter = onDisk("letter.md", "");
  let offered;
  dom.window.showSaveFilePicker = async (options) => {
    offered = options;
    return letter;
  };
  byId("save").click();
  await until(() => told()[1] === "Saved to your computer", "the new document is written");
  check("under the name it was given there", [told()[0], offered.suggestedName], ["letter.md", "untitled.fodt"]);
  delete dom.window.showOpenFilePicker;
  delete dom.window.showSaveFilePicker;

  // --- a large file ---------------------------------------------------------
  await frame();
  byId("close").click();
  await frame();
  const pick = (name, text) => {
    const bytes = Buffer.from(text);
    const large = new dom.window.File([], name);
    large.arrayBuffer = async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length);
    Object.defineProperty(input, "files", { value: [large], configurable: true });
    input.dispatchEvent(new dom.window.Event("change"));
  };
  const dialog = byId("opening-dialog");
  const lines = Array.from({ length: 40000 }, (_, n) => `row ${n},${n},${n * 2}`).join("\n");
  pick("large.csv", lines);
  await until(() => dialog.open, "a large file is said to be opening");
  check("by its name", byId("opening-what").textContent, "Opening large.csv…");
  check("and is imported off the page", workers, 1);
  key(dialog, "k", { ctrlKey: true });
  check("the page's keys wait for it", byId("palette").hidden, true);
  dialog.close();
  await until(() => byId("message").textContent === "large.csv was not opened", "Cancel gives it up");
  check("leaving the page as it was", byId("welcome").hidden, false);

  let turns = 0;
  const answering = setInterval(() => (turns += dialog.open ? 1 : 0), 1);
  pick("large.csv", lines);
  await until(() => byId("name").textContent === "large.fods", "a large file opens");
  clearInterval(answering);
  check("the page answers meanwhile", turns > 10, true);
  check("the worker did the import", answers, 1);
  check("and has the document, with the dialog gone",
    [byId("surface").hidden, dialog.open, shown()], [false, false, "row 0"]);

  // What the import became, which is read on the page.
  byId("save").click();
  await until(() => downloads.length === 3, "it is downloaded");
  const large = Buffer.from(await downloads[2].arrayBuffer());
  byId("close").click();
  await frame();
  pick("large.fods", large);
  await until(() => dialog.open, "an OpenDocument file is said to be opening");
  check("without a worker", workers, 2);
  dialog.close();
  await until(() => byId("message").textContent === "large.fods was not opened", "and can be given up");
  pick("large.fods", large);
  await until(() => byId("name").textContent === "large.fods", "or opened");
  check("the same document", shown(), "row 0");

  // How long the page goes without an answer while something is done.
  const heartbeat = () => {
    const began = performance.now();
    let last = began;
    let longest = 0;
    const beating = setInterval(() => {
      longest = Math.max(longest, performance.now() - last);
      last = performance.now();
    }, 1);
    return () => {
      clearInterval(beating);
      const times = [performance.now() - began, longest].map(Math.round);
      console.log(`     ${times[0]} ms, the page without an answer for ${times[1]} at most`);
      return longest;
    };
  };

  // --- a long text ----------------------------------------------------------
  byId("close").click();
  await frame();
  // No two paragraphs alike, since what is measured once is not measured again.
  const word = (n) => (n * 7919 % 456976 + 456976).toString(26);
  const written = (first, count) => {
    const paragraphs = Array.from({ length: count }, (_, p) =>
      `<text:p>${Array.from({ length: 60 }, (_, w) => word((first + p) * 60 + w)).join(" ")}</text:p>`);
    return `<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text>${paragraphs.join("")}</office:text></office:body></office:document>`;
  };
  const flow = byId("flow");
  const paged = () => flow.classList.contains("paged") && flow.querySelectorAll("canvas.sheet").length;
  const read = heartbeat();
  pick("long.fodt", written(0, 2000));
  await until(() => byId("name").textContent === "long.fodt", "a long text opens");
  await frame();
  check("and says that its pages are being set", [paged(), flow.textContent], [false, "Setting the pages…"]);
  await until(() => paged() > 100, "which come after it");
  check("the page answers while they are set", read() < 500, true);
  pick("long.fodt", written(2000, 2000));
  await frame();
  await frame();
  pick("short.fodt", written(9000, 1));
  await until(() => byId("name").textContent === "short.fodt" && paged(), "another document does not wait for them");
  check("and has its own pages", paged(), 1);

  // --- a long recalculation -------------------------------------------------
  byId("close").click();
  await frame();
  const summed = 100000;
  const summing = 100;
  const one = '<table:table-cell office:value-type="float" office:value="1"/>';
  const total = `<table:table-cell table:formula="of:=SUM([.$B$1:.$B$${summed}])+SUM([.$A$1:.$A$9])" office:value-type="float" office:value="${summed}"/>`;
  pick("sums.fods", `<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:body><office:spreadsheet><table:table table:name="Sheet1">
<table:table-row table:number-rows-repeated="${summing}"><table:table-cell/>${one}${total}</table:table-row>
<table:table-row table:number-rows-repeated="${summed - summing}"><table:table-cell/>${one}</table:table-row>
</table:table></office:spreadsheet></office:body></office:document>`);
  await until(() => byId("name").textContent === "sums.fods", "a sheet of slow formulas opens");
  // Room for a few cells, on a page that is never laid out.
  for (const side of ["clientWidth", "clientHeight"]) {
    Object.defineProperty(byId("surface"), side, { value: 600, configurable: true });
  }
  dom.window.dispatchEvent(new dom.window.Event("resize"));
  await frame();
  const cell = (row, col) =>
    document.querySelector(`td[data-row="${row}"][data-col="${col}"]`).textContent;
  const recalculating = () => byId("message").textContent.startsWith("Recalculating… ");
  const recalculated = heartbeat();
  await enter("5");
  check("what is typed is there before what depends on it", [cell(0, 0), cell(0, 2)], ["5", "100000"]);
  await until(recalculating, "a long recalculation says how far it has got");
  await enter("6");
  await enter("=A2*2");
  key(byId("surface"), "ArrowUp");
  await frame();
  check("what is typed meanwhile waits", [cell(2, 0), recalculating()], ["", true]);
  check("and the formula bar has it", byId("formula").value, "=A2*2");
  await until(() => cell(2, 0) === "12", "and is done afterwards");
  await until(() => !recalculating(), "with the message line given back");
  const longest = recalculated();
  check("in order", [cell(0, 0), cell(1, 0), cell(0, 2)], ["5", "6", "100023"]);
  check("the page answers all along", longest < 500, true);

  // --- what it asked for ----------------------------------------------------
  check("every request is a GET", [...new Set(sent.map((s) => s.method))], ["GET"]);
  check("to the page's own address", sent.every((s) => s.url.startsWith(base)), true);
  check("and all but the probe are there",
    sent.slice(1).filter((s) => s.status !== 200).map((s) => s.url), []);

  console.log(failures === 0 ? "\nstatic page: all checks passed" : `\n${failures} static check(s) failed`);
  process.exit(failures === 0 ? 0 : 1);
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
