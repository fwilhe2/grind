// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

// The page in the person's language (doc/translation.md). Run once per case, since a page speaks
// one language from its start:
//
//   node smoke-german.js browser   — a German browser, and nothing in the settings
//   node smoke-german.js setting   — the setting `language en` over a German browser

const fs = require("fs");
const path = require("path");
const { JSDOM, VirtualConsole } = require("jsdom");

const wanted = process.argv[2];
if (wanted !== "browser" && wanted !== "setting") {
  console.error("usage: node smoke-german.js browser|setting");
  process.exit(2);
}

const here = __dirname;
const html = fs
  .readFileSync(path.join(here, "index.html"), "utf8")
  .replace(/<script type="module">[\s\S]*?<\/script>/, "");

const virtualConsole = new VirtualConsole();
virtualConsole.sendTo(console, { omitJSDOMErrors: true });
virtualConsole.on("jsdomError", (error) => {
  if (!/not implemented/i.test(error.message)) console.error(error);
});

const dom = new JSDOM(html, { pretendToBeVisual: true, url: "http://localhost/", virtualConsole });
Object.defineProperty(dom.window.navigator, "language", { get: () => "de-AT" });
if (wanted === "setting") dom.window.localStorage.setItem("grind.settings", "language en\n");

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
dom.window.fetch = async () => ({ ok: false, status: 404 });

require(path.join(here, ".smoke/grind_web.js"));

let failed = 0;
const check = (ok, what) => {
  if (!ok) failed += 1;
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
};
const byId = (id) => document.getElementById(id);
const settle = async () => {
  for (let i = 0; i < 10; i += 1) await new Promise((resolve) => setTimeout(resolve, 10));
};
const press = (key, options = {}) =>
  dom.window.dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options })
  );
const typed = async (query) => {
  if (byId("palette").hidden) press("k", { ctrlKey: true });
  byId("palette-input").value = query;
  byId("palette-input").dispatchEvent(new dom.window.Event("input", { bubbles: true }));
  await settle();
  return [...document.querySelectorAll("#palette-list li")].map((row) => row.textContent);
};

const said = {
  browser: {
    lang: "de",
    open: "Öffnen …",
    title: "Fett (Strg+B)",
    placeholder: "Befehl oder Ziel eingeben …",
    card: "Monatsbudget",
    query: "zeilen lö",
    row: "Zeilen löschen",
    keys: "Strg+Umschalt+Z",
  },
  setting: {
    lang: "en",
    open: "Open…",
    title: "Bold (Ctrl+B)",
    placeholder: "Type a command, or somewhere to go…",
    card: "Monthly budget",
    query: "delete rows",
    row: "Delete rows",
    keys: "Ctrl+Shift+Z",
  },
}[wanted];

(async () => {
  await settle();
  const same = (what, is, was) => check(is === was, `${what}: ${is}`);
  same("the page's language", document.documentElement.lang, said.lang);
  same("a button", byId("open").textContent, said.open);
  same("a tooltip", byId("s-bold").title, said.title);
  same("a hint in a field", byId("palette-input").placeholder, said.placeholder);
  const card = document.querySelector("#welcome-starters-list .welcome-card-title").textContent;
  same("a starter", card, said.card);

  byId("welcome-sheet").click();
  await settle();
  check(!byId("surface").hidden, "a new spreadsheet opens");
  const rows = await typed(said.query);
  check(rows.some((row) => row.startsWith(said.row)), `the palette finds a command by its name: ${rows[0]}`);
  press("Escape");
  const redo = await typed(wanted === "browser" ? "tastenk" : "keyboard");
  check(redo.length > 0, `and the shortcuts: ${redo[0]}`);
  byId("palette-input").dispatchEvent(
    new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })
  );
  await settle();
  check(byId("keys").textContent.includes(said.keys), `a shortcut is spelt as the keyboard has it: ${said.keys}`);

  if (failed) {
    console.error(`${failed} check(s) failed`);
    process.exit(1);
  }
  console.log(`in ${said.lang}: all checks passed`);
  process.exit(0);
})();
