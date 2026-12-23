// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

// A link to a document on `grind serve` (doc/server.md), followed as a browser follows it: the
// server's answer to `/d/{id}` is where the page starts. Run by smoke.sh beside smoke-server.js,
// once per outcome, since the module starts once per process:
//
//   node smoke-link.js opens   — the document is open, and saves back to the server
//   node smoke-link.js gone    — the server has no such document, and the welcome pane says so

const fs = require("fs");
const path = require("path");
const { JSDOM, VirtualConsole } = require("jsdom");

const outcome = process.argv[2];
if (outcome !== "opens" && outcome !== "gone") {
  console.error("usage: node smoke-link.js opens|gone");
  process.exit(2);
}

const here = __dirname;
const server = `http://127.0.0.1:${process.env.GRIND_SMOKE_PORT}`;
const nodeFetch = globalThis.fetch;

let failed = 0;
const check = (ok, what) => {
  if (!ok) failed += 1;
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
};

(async () => {
  const { docs } = await (await nodeFetch(`${server}/api/v1/docs`)).json();
  const doc = docs.find((d) => d.name === "budget.fods");
  const link = `${server}/d/${outcome === "opens" ? doc.id : "000000000000"}`;
  const answer = await nodeFetch(link, { redirect: "manual" });
  const url = new URL(answer.headers.get("Location"), link).href;
  check(answer.status === 302 && url.startsWith(`${server}/?open=`), `the link leads to the page: ${url}`);

  const html = fs
    .readFileSync(path.join(here, "index.html"), "utf8")
    .replace(/<script type="module">[\s\S]*?<\/script>/, "");
  const virtualConsole = new VirtualConsole();
  virtualConsole.sendTo(console, { omitJSDOMErrors: true });
  virtualConsole.on("jsdomError", (error) => {
    if (!/not implemented/i.test(error.message)) console.error(error);
  });
  const dom = new JSDOM(html, { pretendToBeVisual: true, url, runScripts: "dangerously", virtualConsole });
  const root = dom.window.document.documentElement;
  check(root.hasAttribute("data-opening"), "the page is marked as opening before the module is there");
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
  dom.window.fetch = (to, init) => nodeFetch(new URL(to, `${server}/`), init);
  require(path.join(here, ".smoke/grind_web.js"));

  const byId = (id) => document.getElementById(id);
  for (let n = 0; n < 200 && root.hasAttribute("data-opening"); n += 1) {
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  check(!root.hasAttribute("data-opening"), "the opening mark is off");
  // The header is drawn with the next frame.
  await new Promise((resolve) => setTimeout(resolve, 100));
  if (outcome === "opens") {
    check(byId("name").textContent === "budget.fods", `the document is open: ${byId("name").textContent}`);
    check(byId("doc-state").textContent === "Saved on the server",
      `as the server's own: ${byId("doc-state").textContent}`);
  } else {
    check(!byId("welcome").hidden, "the welcome pane is shown");
    check(byId("message").textContent.includes("gone"), `and says why: ${byId("message").textContent}`);
  }

  if (failed) {
    console.error(`${failed} check(s) failed`);
    process.exit(1);
  }
  console.log("link: all checks passed");
  process.exit(0);
})();
