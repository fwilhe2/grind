// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

// The page against a real `grind serve` (doc/server.md): smoke.js is the page on its own, this is
// the same module with a server behind it. Run by smoke.sh, which starts the server on a free
// port over a git repository holding budget.fods and passes both in the environment.

const fs = require("fs");
const path = require("path");
const { execFileSync } = require("child_process");
const { JSDOM, VirtualConsole } = require("jsdom");

const here = __dirname;
const port = process.env.GRIND_SMOKE_PORT;
const store = process.env.GRIND_SMOKE_DIR;
const html = fs
  .readFileSync(path.join(here, "index.html"), "utf8")
  .replace(/<script type="module">[\s\S]*?<\/script>/, "");

const virtualConsole = new VirtualConsole();
virtualConsole.sendTo(console, { omitJSDOMErrors: true });
virtualConsole.on("jsdomError", (error) => {
  if (!/not implemented/i.test(error.message)) console.error(error);
});
const dom = new JSDOM(html, { pretendToBeVisual: true, url: "http://localhost/", virtualConsole });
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

// The page's relative requests reach the server that, in a browser, would have served it, by way
// of a proxy that says who logged in.
const nodeFetch = globalThis.fetch;
const sent = [];
dom.window.fetch = async (url, init = {}) => {
  url = String(url);
  if (/^[a-z]+:\/\//i.test(url)) throw new Error(`fetch left the page's own files: ${url}`);
  sent.push(`${init.method ?? "GET"} ${url}`);
  if (!url.startsWith("api/")) return { ok: false, status: 404 };
  // A slow list, which nothing the page does next may have to wait for.
  if (url === "api/v1/docs" && !init.method) await new Promise((resolve) => setTimeout(resolve, 200));
  return nodeFetch(`http://127.0.0.1:${port}/${url}`,
    { ...init, headers: { ...init.headers, "Remote-User": "anna" } });
};

// The answers a person would give the page's questions, set before each one is asked.
let agree = true;
let asked = 0;
dom.window.confirm = () => {
  asked += 1;
  return agree;
};
// jsdom has no modal dialogs and no file picker.
dom.window.HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
dom.window.HTMLDialogElement.prototype.close = function () {
  this.open = false;
};
let picked = 0;
dom.window.HTMLInputElement.prototype.click = function () {
  picked += 1;
};

require(path.join(here, ".smoke/grind_web.js"));

const byId = (id) => document.getElementById(id);
const frame = () => new Promise((resolve) => dom.window.requestAnimationFrame(resolve));
const shown = () => document.querySelector("td.active").textContent;
const press = (key, modifiers = {}) =>
  byId("surface").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...modifiers })
  );
const type = (text) => {
  press(text[0]);
  byId("formula").value = text;
  byId("formula").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
};
const enter = async (text) => {
  type(text);
  press("Enter");
  await frame();
};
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
const command = async (query) => {
  palette("k", { ctrlKey: true });
  paletteType(query);
  paletteEnter();
  await frame();
};
const library = () =>
  [...document.querySelectorAll("#welcome-server-list button")].map((b) => b.textContent);
const state = () => byId("doc-state").textContent;
// Answer the name dialog, which is what a save as and a rename ask with.
const nameIt = (name) => {
  byId("name-as-name").value = name;
  byId("name-as-agree").click();
};
const message = () => byId("message").textContent;
const onDisk = (name) => fs.readFileSync(path.join(store, name), "utf8");
const commits = () =>
  execFileSync("git", ["-C", store, "log", "--format=%s"], { encoding: "utf8" }).trim().split("\n");

// Requests are real ones, so a check waits for what it is about rather than for a frame.
const until = async (what, label) => {
  for (let n = 0; n < 200; n++) {
    if (what()) return true;
    await new Promise((resolve) => setTimeout(resolve, 25));
    await frame();
  }
  console.log(`FAIL ${label} (timed out)`);
  failures += 1;
  return false;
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

(async () => {
  await until(() => !byId("welcome-server").hidden, "the probe finds the server");
  check("the page asked the server what it is", sent[0], "GET api/v1/hello");
  await until(() => library().length > 0, "the library arrives");
  check("the welcome pane lists the server's documents", library(), ["budget.fods"]);
  check("and who saves them", byId("welcome-server-who").textContent, "You save as anna.");
  check("and says where documents go", byId("welcome-hint").textContent.includes("server"), true);

  document.querySelector("#welcome-server-list button").click();
  await until(() => !byId("surface").hidden, "a library document opens");
  check("under its name on the server", byId("name").textContent, "budget.fods");
  // What a `grind` command that would write over it looks for.
  const open = () => {
    const dir = path.join(store, ".grind/open");
    return fs.existsSync(dir) ? fs.readdirSync(dir).length : 0;
  };
  await until(() => open() === 1, "the server notes that it is open");
  dom.window.dispatchEvent(new dom.window.Event("pagehide"));
  await until(() => open() === 0, "until the page goes away");
  dom.window.dispatchEvent(new dom.window.Event("pageshow"));
  await until(() => open() === 1, "and again when it comes back");

  // B1, a number on one line of the file.
  press("ArrowRight");
  await enter("7");
  check("an edit is told beside the name", [byId("save").textContent, state()], ["Save", "Edited"]);
  byId("save").click();
  await until(() => message().includes("on the server"), "Save writes back");
  check("and so is saving it", state(), "Saved on the server");
  check("Save writes it back", message(), "Saved budget.fods on the server as anna");
  check("into the file", onDisk("budget.fods").includes('office:value="7"'), true);
  check("as a commit", commits()[0], "Save budget.fods");
  check("whose author is who the proxy said", execFileSync("git", ["-C", store, "log", "-1",
    "--format=%an, %cn"], { encoding: "utf8" }).trim(), "anna, Smoke");
  check("of one line", execFileSync("git", ["-C", store, "show", "--numstat", "--format=", "HEAD"],
    { encoding: "utf8" }).trim(), "1\t1\tbudget.fods");
  check("and nothing was downloaded", downloads.length, 0);

  // Open… offers both places, and what another program put in the directory meanwhile.
  const offered = () => [...document.querySelectorAll("#open-from-list button")];
  fs.writeFileSync(path.join(store, "plan.fods"), onDisk("budget.fods"));
  byId("open").click();
  check("Open… asks where from", [byId("open-from").open, picked], [true, 0]);
  await until(() => offered().length === 2, "the dialog lists the server's documents as they are now");
  byId("open-from-filter").value = "PLAN";
  byId("open-from-filter").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
  check("its field narrows them", offered().map((b) => b.textContent), ["plan.fods"]);
  byId("open-from-filter").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  await until(() => byId("name").textContent === "plan.fods", "Return opens the first of them");
  check("and the dialog is gone", byId("open-from").open, false);
  byId("open").click();
  document.querySelector('#open-from [data-command="doc.open-here"]').click();
  check("the other choice is this computer's files", [byId("open-from").open, picked], [false, 1]);

  // Closing: straight back to the library after a save, a question before losing anything.
  asked = 0;
  byId("close").click();
  await frame();
  check("close goes back to the library", [byId("welcome").hidden, asked], [false, 0]);
  await until(() => open() === 0, "a closed document is open nowhere");
  await until(() => library().length === 2, "which is listed afresh");
  fs.unlinkSync(path.join(store, "plan.fods"));
  document.querySelector("#welcome-server-list button").click();
  await until(() => byId("name").textContent === "budget.fods", "a document opens after another closed");
  press("ArrowRight");
  await enter("6");
  agree = false;
  byId("close").click();
  await frame();
  check("with unsaved changes it asks, and No keeps the document", [asked, byId("surface").hidden], [1, false]);
  agree = true;
  press("z", { ctrlKey: true });
  await frame();

  // Another program saves the same cell first. There is no `EventSource` in this page: the save
  // finds out by itself (smoke-merge.js is two pages that hear of each other).
  const settle = async (side) => {
    await until(() => byId("merge").open, "the clash is asked");
    document.querySelector(`#merge-clashes input[value="${side}"]`).checked = true;
    byId("merge-form").dispatchEvent(new dom.window.Event("submit", { bubbles: true, cancelable: true }));
  };
  fs.writeFileSync(path.join(store, "budget.fods"), onDisk("budget.fods").replace('office:value="7"', 'office:value="8"'));
  press("ArrowUp");
  await enter("9");
  byId("save").click();
  await until(() => byId("merge").open, "a stale save asks");
  check("a stale save is refused, and the file left alone", onDisk("budget.fods").includes('office:value="8"'), true);
  byId("merge-cancel").click();
  await until(() => message().includes("not saved"), "not now");
  check("nor is anything lost here", state(), "Edited");
  byId("save").click();
  await settle("mine");
  await until(() => message().startsWith("Saved"), "keeping mine is a choice");
  check("keeping mine is a choice", [message(), onDisk("budget.fods").includes('office:value="9"')],
    ["Saved budget.fods on the server as anna, together with what somebody saved", true]);

  await command("Copy link");
  check("Copy link says the document's address", /^http:\/\/localhost\/d\/[0-9a-f]{12}$/.test(message()), true);

  await command("Earlier versions");
  await until(() => paletteRows().some((row) => row.startsWith("Version: ")), "the versions are listed");
  check("with who saved them", paletteRows().some((row) => row.includes("· anna")), true);
  check("the versions are listed, newest first",
    paletteRows().filter((row) => row.startsWith("Version: ")).length >= 2, true);
  palette("Escape");

  byId("save-more").click();
  const offeredToSave = [...document.querySelectorAll("#save-menu button:not([hidden])")];
  check("the menu beside Save", offeredToSave.map((b) => b.textContent.trim()),
    ["Save as…", "Download a copy", "Export PDF…", "Earlier versions…"]);
  offeredToSave[1].click();
  await frame();
  check("a copy is a download, and still called by its name", downloads.length, 1);
  byId("save-more").click();
  offeredToSave[0].click();
  check("Save as… asks for a name", [byId("name-as").open, byId("name-as-name").value], [true, "budget.fods"]);
  byId("name-as-agree").click();
  await until(() => byId("name-as-problem").textContent !== "", "a taken name");
  check("a taken name is said where it was typed", [byId("name-as").open, byId("name-as-problem").textContent],
    [true, "budget.fods already exists"]);
  nameIt("copy");
  await until(() => message().includes("copy.fods"), "save as a new document");
  check("a copy goes up under a new name", [byId("name").textContent, state()], ["copy.fods", "Saved on the server"]);
  check("as a file of its own", fs.existsSync(path.join(store, "copy.fods")), true);

  byId("name").click();
  nameIt("renamed");
  await until(() => message().includes("Renamed"), "rename");
  check("a click on the name renames it in place", [fs.existsSync(path.join(store, "copy.fods")), fs.existsSync(path.join(store, "renamed.fods"))], [false, true]);

  // A folder is part of the name: the document moves, and the list shows it there.
  byId("name").click();
  check("the name dialog says how to name a folder", byId("name-as-hint").hidden, false);
  nameIt("trip/packing");
  await until(() => message().includes("trip/packing.fods"), "move into a folder");
  check("a folder in the name moves it there", fs.existsSync(path.join(store, "trip/packing.fods")), true);
  byId("close").click();
  await until(() => document.querySelector("#welcome-server-list h3"), "the library shows the folder");
  check("the library lists it under its folder",
    [...byId("welcome-server-list").children].map((e) => `${e.localName} ${e.textContent}`),
    ["button budget.fods", "h3 trip", "button packing.fods"]);
  [...document.querySelectorAll("#welcome-server-list button")].at(-1).click();
  await until(() => !byId("surface").hidden, "it opens from there");
  check("it opens from there", byId("name").textContent, "trip/packing.fods");
  byId("name").click();
  check("and the dialog has its whole path", [byId("name-as-name").value,
    byId("name-as-name").value.slice(byId("name-as-name").selectionStart, byId("name-as-name").selectionEnd)],
    ["trip/packing.fods", "packing"]);
  nameIt("renamed");
  await until(() => message().includes("Renamed to renamed.fods"), "a name alone is back at the top");
  check("a name alone is back at the top", fs.existsSync(path.join(store, "renamed.fods")), true);

  await command("Delete from the server");
  await until(() => message().includes("Deleted"), "delete");
  check("and deleted", fs.existsSync(path.join(store, "renamed.fods")), false);
  check("which takes it out of the palette's server verbs",
    (palette("k", { ctrlKey: true }), paletteType("Delete from the server"), paletteRows().length), 0);
  palette("Escape");
  check("and leaves it here, kept nowhere", state(), "Not saved yet");

  // A draft of a server's document is still that document, so a stale one is asked about.
  byId("close").click();
  await frame();
  const listed = await (await dom.window.fetch("api/v1/docs")).json();
  const { id } = listed.docs.find((doc) => doc.name === "budget.fods");
  const kept = onDisk("budget.fods").replace('office:value="9"', 'office:value="10"');
  dom.window.localStorage.setItem("grind.draft.gone.1",
    ["budget.fods", Date.now(), id, '"stale"', Buffer.from(kept).toString("base64")].join("\n"));
  byId("welcome-sheet").click();
  await frame();
  byId("close").click();
  await until(() => !byId("welcome-drafts").hidden, "a draft is offered");
  document.querySelector("[data-draft]").click();
  await frame();
  check("a draft is still the server's document", [byId("name").textContent, state()], ["budget.fods", "Edited"]);
  byId("save").click();
  await until(() => byId("merge").open, "over a newer version only when asked");
  check("which has nothing to compare it with", document.querySelector("#merge-clashes legend").textContent,
    "The whole document — the version both were made from is gone");
  await settle("mine");
  await until(() => state() === "Saved on the server", "the draft is saved");
  check("a draft is saved", onDisk("budget.fods").includes('office:value="10"'), true);

  // A new document has no place on the server until Save asks for one.
  byId("close").click();
  await frame();
  byId("welcome-sheet").click();
  await frame();
  await enter("Holiday: plans");
  check("a new document is not saved yet", state(), "Not saved yet");
  press("s", { ctrlKey: true });
  check("Save asks what to call it, and suggests its title",
    [byId("name-as").open, byId("name-as-name").value], [true, "Holiday plans.fods"]);
  byId("name-as-agree").click();
  await until(() => state() === "Saved on the server", "the new document is stored");
  check("and stores it", onDisk("Holiday plans.fods").includes("Holiday: plans"), true);
  await enter("5");
  press("s", { ctrlKey: true });
  await until(() => message() === "Saved Holiday plans.fods on the server as anna", "the second save");
  check("after which Save just saves", byId("name-as").open, false);

  // Check every document: what is found is listed by document, and opens where it was found.
  fs.writeFileSync(path.join(store, "sums.fods"), onDisk("budget.fods").replace(
    /<table:table-cell /, '<table:table-cell table:formula="of:=[.Z99]*2" '));
  byId("close").click();
  await frame();
  byId("welcome-server-check").click();
  await until(() => !byId("welcome-server-found").hidden, "the library is checked");
  const place = [...document.querySelectorAll("#welcome-server-list button")]
    .find((b) => b.textContent.includes("Z99"));
  check("a finding says where and what", /^\S+\.A1 — warning: .*Z99/.test(place?.textContent ?? ""), true);
  check("under its document's name",
    [...document.querySelectorAll("#welcome-server-list h3")].some((h) => h.textContent === "sums.fods"), true);
  place.click();
  await until(() => byId("name").textContent === "sums.fods", "a finding opens its document");
  check("at the place", [byId("problems").hidden, byId("formula").value], [true, "=Z99*2"]);
  byId("close").click();
  await frame();
  check("the findings are still there after it", byId("welcome-server-back").hidden, false);
  byId("welcome-server-back").click();
  check("and All documents goes back to the library", library().includes("sums.fods"), true);

  // Search every document: the same list, and Return is what asks.
  const search = (text) => {
    byId("welcome-server-search").value = text;
    byId("welcome-server-search").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
    byId("welcome-server-search").dispatchEvent(
      new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  };
  search("holiday: PLANS");
  await until(() => !byId("welcome-server-found").hidden, "a search answers");
  check("a search says how much it found", byId("welcome-server-found").textContent,
    "1 place says “holiday: PLANS”");
  check("and where", library(), ["Sheet1.A1 — Holiday: plans"]);
  search("nowhere to be found");
  await until(() => library().length === 0, "a search that finds nothing");
  check("a search that finds nothing says so", byId("welcome-server-found").textContent,
    "No document says “nowhere to be found”");
  search("");
  check("an emptied field is the library again", library().includes("Holiday plans.fods"), true);

  check("every request went to the server under api/v1/, or beside the page",
    sent.every((line) => line.startsWith("GET") || line.includes("api/v1/")), true);

  console.log(failures === 0 ? "\nall server checks passed" : `\n${failures} server check(s) failed`);
  process.exit(failures === 0 ? 0 : 1);
})();
