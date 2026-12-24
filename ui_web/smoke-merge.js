// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

// Two people in one document of a real `grind serve`: each a page of its own (a worker with its
// own jsdom and its own module), both on the store smoke.sh made. What one saves reaches the
// other, and no edit of either is lost unless a person said so.

const fs = require("fs");
const path = require("path");
const { Worker, isMainThread, parentPort, workerData } = require("worker_threads");

const here = __dirname;
const port = process.env.GRIND_SMOKE_PORT;
const store = process.env.GRIND_SMOKE_DIR;

if (isMainThread) people();
else page(workerData.who);

// --- one person's page ---

function page(who) {
  const { JSDOM, VirtualConsole } = require("jsdom");
  const html = fs
    .readFileSync(path.join(here, "index.html"), "utf8")
    .replace(/<script type="module">[\s\S]*?<\/script>/, "");
  const virtualConsole = new VirtualConsole();
  virtualConsole.sendTo(console, { omitJSDOMErrors: true });
  virtualConsole.on("jsdomError", (error) => {
    if (!/not implemented/i.test(error.message)) console.error(error);
  });
  const dom = new JSDOM(html, { pretendToBeVisual: true, url: "http://localhost/", virtualConsole });
  const nodeFetch = globalThis.fetch;
  global.window = dom.window;
  for (const key of Object.getOwnPropertyNames(dom.window)) {
    if (key in global) continue;
    try {
      global[key] = dom.window[key];
    } catch {}
  }
  global.document = dom.window.document;

  // The proxy with the login.
  const ask = (url, init = {}) =>
    nodeFetch(`http://127.0.0.1:${port}/${url}`,
      { ...init, headers: { ...init.headers, "Remote-User": who } });
  // And the page's own files, of which only the dictionaries are asked for.
  dom.window.fetch = async (url, init) =>
    String(url).startsWith("api/") ? ask(url, init)
      : new Response(fs.readFileSync(path.join(here, "../spell", String(url))));

  // jsdom has none: the part of it the page uses, over the same proxy.
  let listening = false;
  global.EventSource = class {
    constructor(url) {
      listening = false;
      this.readyState = 0;
      this.ending = new AbortController();
      this.listen(url).catch(() => {}).finally(() => (this.readyState = 2));
    }
    async listen(url) {
      const reply = await ask(url, { signal: this.ending.signal });
      this.readyState = 1;
      let waiting = "";
      for await (const bytes of reply.body) {
        waiting += Buffer.from(bytes).toString();
        const events = waiting.split("\n\n");
        waiting = events.pop();
        for (const event of events) {
          if (event.startsWith("data: ")) {
            this.onmessage?.(new dom.window.MessageEvent("message", { data: event.slice(6) }));
            listening = true;
          }
        }
      }
    }
    close() {
      this.ending.abort();
    }
  };

  let asked = 0;
  dom.window.confirm = () => {
    asked += 1;
    return true;
  };
  dom.window.HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  dom.window.HTMLDialogElement.prototype.close = function () {
    this.open = false;
  };

  require(path.join(here, ".smoke/grind_web.js"));

  const byId = (id) => document.getElementById(id);
  const frame = () => new Promise((resolve) => dom.window.requestAnimationFrame(resolve));
  const event = (name, init = {}) => new dom.window.Event(name, { bubbles: true, cancelable: true, ...init });
  const p = {
    byId,
    frame,
    asked: () => asked,
    // Whether the server has said how the document is, and so tells what happens to it from here on.
    listening: () => listening,
    message: () => byId("message").textContent,
    state: () => byId("doc-state").textContent,
    name: () => byId("name").textContent,
    notice: () => (byId("server-notice").hidden ? null : byId("server-notice-text").textContent),
    key: (pane, key, modifiers = {}) =>
      (byId(pane) ?? document).dispatchEvent(
        new dom.window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...modifiers })),
    async command(query) {
      p.key("whole page", "k", { ctrlKey: true });
      byId("palette-input").value = query;
      byId("palette-input").dispatchEvent(event("input"));
      p.key("palette-input", "Enter");
      await frame();
    },
    async goTo(address) {
      await p.command(address);
    },
    // Into the cell at `address`, as a person types it.
    async enter(address, text) {
      await p.goTo(address);
      p.key("surface", text[0]);
      byId("formula").value = text;
      byId("formula").dispatchEvent(event("input"));
      p.key("surface", "Enter");
      await frame();
    },
    async cell(address) {
      await p.goTo(address);
      return byId("formula").value;
    },
    async open(name) {
      byId("open").click();
      const button = () =>
        [...document.querySelectorAll("#open-from-list button")].find((b) => b.textContent === name);
      await p.until(button, `${name} is offered`);
      button().click();
      await p.until(() => p.name() === name, `${name} opens`);
      await frame();
    },
    // The questions of the merge dialog, or null when it asks none.
    questions: () =>
      byId("merge").open
        ? [...document.querySelectorAll("#merge-clashes fieldset")].map((row) => ({
            where: row.querySelector("legend").textContent,
            says: [...row.querySelectorAll(".merge-text")].map((side) => side.textContent),
            titles: [...row.querySelectorAll(".merge-title")].map((side) => side.textContent),
            open: [...row.querySelectorAll("input")].map((radio) => !radio.disabled),
          }))
        : null,
    choose: (side) => {
      document.querySelector(`#merge-clashes input[value="${side}"]`).checked = true;
    },
    submit: (form) => byId(form).dispatchEvent(event("submit")),
    look: (hidden) => {
      Object.defineProperty(document, "hidden", { value: hidden, configurable: true });
      document.dispatchEvent(event("visibilitychange"));
    },
    async until(what, label) {
      for (let n = 0; n < 400; n++) {
        // The status bar is drawn a frame after what it is about.
        if (await what()) return frame();
        await new Promise((resolve) => setTimeout(resolve, 25));
        await frame();
      }
      throw new Error(`${who} waited for: ${label} — “${p.message()}”, ${p.state()}, ${p.notice()}`);
    },
  };

  parentPort.on("message", async ({ code, args }) => {
    try {
      parentPort.postMessage({ value: await eval(code)(p, ...args) });
    } catch (error) {
      parentPort.postMessage({ error: error.message });
    }
  });
}

// --- the two of them ---

async function people() {
  let failures = 0;
  const check = (label, actual, expected) => {
    const ok = JSON.stringify(actual) === JSON.stringify(expected);
    if (!ok) failures += 1;
    console.log(`${ok ? "ok  " : "FAIL"} ${label}` + (ok ? "" :
      `\n       expected ${JSON.stringify(expected)}\n       got      ${JSON.stringify(actual)}`));
  };
  const person = (who) => {
    const worker = new Worker(__filename, { workerData: { who } });
    // `does` runs in the page and sees nothing of this file but its arguments.
    return (does, ...args) =>
      new Promise((resolve, reject) => {
        worker.once("message", ({ value, error }) => (error ? reject(new Error(error)) : resolve(value)));
        worker.postMessage({ code: `(${does})`, args });
      });
  };
  const file = (name) => path.join(store, name);
  const read = (name) => fs.readFileSync(file(name), "utf8");
  const says = (name, ...texts) => texts.map((text) => read(name).includes(`>${text}<`));
  const opened = (name) => [
    async (p, name) => {
      await p.until(() => !p.byId("welcome-server").hidden, "the server");
      await p.open(name);
      // What happened before a page listened has no name to it: "somebody".
      await p.until(p.listening, "the server is listened to");
    },
    name,
  ];
  const enter = async (p, at, text) => p.enter(at, text);
  const save = async (p) => p.byId("save").click();
  const saved = async (p) => {
    p.byId("save").click();
    await p.until(() => p.state() === "Saved on the server", "saved");
    return p.message();
  };

  fs.copyFileSync(file("budget.fods"), file("shared.fods"));
  const anna = person("anna");
  const ben = person("ben");
  await anna(...opened("shared.fods"));
  await ben(...opened("shared.fods"));

  // Nothing unsaved: the other's version is simply there, at the same place.
  await ben(async (p) => p.goTo("D4"));
  await anna(enter, "C5", "first");
  await anna(saved);
  check("a page with nothing unsaved shows the other's save", await ben(async (p) => {
    await p.until(() => p.message().includes("anna saved it"), "the reload");
    return [p.message(), p.state(), p.byId("formula").value, await p.cell("C5")];
  }), ["shared.fods is now as anna saved it", "Saved on the server", "", "first"]);

  // Half a cell is not pulled away.
  await ben(async (p) => {
    await p.goTo("D4");
    p.key("surface", "h");
    p.byId("formula").value = "half";
    p.byId("formula").dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await anna(enter, "C6", "second");
  await anna(saved);
  check("while something is typed it only says so", await ben(async (p) => {
    await p.until(() => p.notice(), "the notice");
    return [p.notice(), p.byId("server-notice-go").textContent, p.byId("formula").value];
  }), ["anna saved shared.fods on the server.", "Show it", "half"]);
  await ben(async (p) => {
    p.key("surface", "Enter");
    await p.frame();
  });

  // Different cells: both are kept and nobody is asked.
  check("a save after somebody else's keeps both", await ben(saved),
    "Saved shared.fods on the server as ben, together with what anna saved");
  check("in the file", says("shared.fods", "first", "second", "half"), [true, true, true]);
  check("with no question", await ben(async (p) => [p.questions(), p.notice(), p.asked()]), [null, null, 0]);
  check("and the other page has them all", await anna(async (p) => {
    await p.until(() => p.message().includes("ben saved it"), "the reload");
    return [await p.cell("D4"), await p.cell("C6")];
  }), ["half", "second"]);

  // Two saves pressed one after the other are two saves of one person.
  await ben(async (p) => {
    await p.enter("E1", "quick");
    p.byId("save").click();
    await p.enter("E2", "brown");
    p.byId("save").click();
    await p.until(() => p.state() === "Saved on the server", "both saves");
  });
  check("a save pressed during a save is done after it", says("shared.fods", "quick", "brown"), [true, true]);
  await anna(async (p) => p.until(async () => (await p.cell("E2")) === "brown", "anna has it too"));

  // One cell, two answers.
  await ben(enter, "D1", "of ben");
  await ben(enter, "F1", "only ben");
  await anna(enter, "D1", "of anna");
  await anna(saved);
  await ben(async (p) => p.until(() => p.notice(), "the notice"));
  check("the notice says what is unsaved", await ben(async (p) => p.notice()),
    "anna saved shared.fods on the server. What you changed is here and not saved yet.");
  await ben(save);
  await ben(async (p) => p.until(() => p.questions(), "the question"));
  check("a clash is asked, with both sides", await ben(async (p) => p.questions()), [{
    where: "Sheet1.D1 — value", says: ['"of ben"', '"of anna"'], titles: ["Yours", "Theirs (anna)"], open: [true, true],
  }]);
  await ben(async (p) => p.submit("merge-form"));
  check("and not guessed", await ben(async (p) => [p.byId("merge").open, p.byId("merge-problem").textContent]),
    [true, "One is still to be chosen."]);
  check("nothing is written meanwhile", says("shared.fods", "of anna", "of ben", "only ben"), [true, false, false]);
  // Save pressed again under the dialog, and a second save of the other's.
  await ben(save);
  await anna(enter, "G1", "late");
  await anna(saved);
  check("a merge that is overtaken goes on with the newest", await ben(async (p) => {
    p.choose("mine");
    p.submit("merge-form");
    await p.until(() => p.state() === "Saved on the server", "the merged save");
    return p.message();
  }), "Saved shared.fods on the server as ben, together with what anna saved");
  check("and has everything", says("shared.fods", "of ben", "only ben", "late", "of anna"), [true, true, true, false]);
  await anna(async (p) => p.until(async () => (await p.cell("F1")) === "only ben", "anna has it too"));

  // Not now, then a copy.
  await ben(enter, "D1", "ben again");
  await anna(enter, "D1", "anna again");
  await anna(saved);
  await ben(async (p) => {
    await p.until(() => p.notice(), "the notice");
    p.byId("server-notice-go").click();
    await p.until(() => p.questions(), "the question");
    p.byId("merge-cancel").click();
    await p.frame();
  });
  check("Not now leaves the page as it was", await ben(async (p) => {
    await p.until(() => !p.byId("merge").open, "closed");
    return [p.state(), await p.cell("D1")];
  }), ["Edited", "ben again"]);
  await ben(save);
  await ben(async (p) => {
    await p.until(() => p.questions(), "the question");
    p.byId("merge-copy").click();
    await p.until(() => p.byId("name-as").open, "the name");
  });
  check("a copy is offered a name", await ben(async (p) => p.byId("name-as-name").value), "shared copy.fods");
  await ben(async (p) => {
    p.submit("name-as-form");
    await p.until(() => p.name() === "shared copy.fods", "the copy");
  });
  check("both are there", [says("shared copy.fods", "ben again"), says("shared.fods", "anna again", "ben again")],
    [[true], [true, false]]);

  // Two at once, and a change nothing goes together with.
  await ben(...opened("shared.fods"));
  await ben(enter, "D1", "ben 1");
  await ben(enter, "D2", "ben 2");
  await anna(enter, "D1", "anna 1");
  await anna(enter, "D2", "anna 2");
  await anna(saved);
  await ben(save);
  await ben(async (p) => p.until(() => p.questions()?.length === 2, "two questions"));
  await ben(async (p) => {
    p.byId("merge-all-theirs").click();
    document.querySelector('#merge-clashes input[value="mine"]').click();
    p.submit("merge-form");
    await p.until(() => p.state() === "Saved on the server", "the merged save");
  });
  check("each question has its own answer", says("shared.fods", "ben 1", "anna 1", "ben 2", "anna 2"),
    [true, false, false, true]);
  await anna(async (p) => p.until(async () => (await p.cell("D1")) === "ben 1", "anna has it too"));
  await ben(enter, "D1", "ben before");
  await anna(async (p) => {
    await p.goTo("A1");
    await p.command("Insert row above");
  });
  await anna(saved);
  await ben(save);
  await ben(async (p) => p.until(() => p.questions(), "the question"));
  check("rows that moved are one question about all of it", await ben(async (p) => p.questions().map((q) => q.where)),
    ["The whole document — structure"]);
  await ben(async (p) => {
    p.choose("theirs");
    p.submit("merge-form");
    await p.until(() => p.message().includes("nothing of yours"), "theirs");
  });
  check("settled for theirs", [says("shared.fods", "ben before"), await ben(async (p) => p.cell("D2"))], [[false], "ben 1"]);

  // Out of view the page does not listen, and catches up when it is looked at.
  await ben(async (p) => p.look(true));
  await anna(enter, "J1", "unseen");
  await anna(saved);
  check("a page looked at again is up to date", await ben(async (p) => {
    const before = await p.cell("J1");
    p.look(false);
    await p.until(async () => (await p.cell("J1")) === "unseen", "it catches up");
    return before;
  }), "");

  // Renamed under the page, then deleted.
  await ben(enter, "H2", "kept");
  await anna(async (p) => {
    p.byId("name").click();
    p.byId("name-as-name").value = "ours";
    p.submit("name-as-form");
    await p.until(() => p.name() === "ours.fods", "renamed");
  });
  check("a rename reaches the page", await ben(async (p) => {
    await p.until(() => p.name() === "ours.fods", "the new name");
    return p.message();
  }), "anna renamed this document to ours.fods");
  await ben(saved);
  check("which saves under it", [says("ours.fods", "kept"), fs.existsSync(file("shared.fods"))], [[true], false]);
  await anna(async (p) => p.until(async () => (await p.cell("H2")) === "kept", "anna has it"));
  await ben(enter, "H3", "survives");
  await anna(async (p) => {
    await p.command("Delete from the server");
    await p.until(() => p.message().includes("Deleted"), "deleted");
  });
  check("a deletion reaches it too, and takes nothing", await ben(async (p) => {
    await p.until(() => p.state() === "Not saved yet", "it is told");
    return [p.message(), await p.cell("H3")];
  }), ["anna deleted ours.fods from the server. It is still open here; Save puts it back.", "survives"]);
  await ben(async (p) => {
    p.byId("save").click();
    await p.until(() => p.byId("name-as").open, "the name");
    p.submit("name-as-form");
    await p.until(() => p.state() === "Saved on the server", "saved again");
  });
  check("Save puts it back", says("ours.fods", "survives", "kept"), [true, true]);

  // Deleted while nobody listens: the save finds out.
  await ben(enter, "H4", "still");
  await ben(async (p) => p.look(true));
  fs.unlinkSync(file("ours.fods"));
  check("a save of a document that is gone says so", await ben(async (p) => {
    p.byId("save").click();
    await p.until(() => p.state() === "Not saved yet", "it is told");
    p.look(false);
    p.byId("save").click();
    await p.until(() => p.byId("name-as").open, "the name");
    p.submit("name-as-form");
    await p.until(() => p.state() === "Saved on the server", "saved again");
    return p.cell("H4");
  }), "still");

  // Another program left something that is no spreadsheet.
  await ben(enter, "H5", "mine alone");
  fs.writeFileSync(file("ours.fods"), "<office:document");
  await ben(save);
  await ben(async (p) => p.until(() => p.questions(), "the question"));
  check("a version that cannot be read can only be replaced", await ben(async (p) => p.questions().map((q) => [q.where, q.open])),
    [["The whole document — the version on the server cannot be read", [true, false]]]);
  check("and is left alone until then", read("ours.fods"), "<office:document");
  await ben(async (p) => {
    p.choose("mine");
    p.submit("merge-form");
    await p.until(() => p.state() === "Saved on the server", "replaced");
  });
  check("by this page's", says("ours.fods", "mine alone", "still"), [true, true]);

  // Paragraphs.
  const letter = (...paragraphs) =>
    `<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text>${
      paragraphs.map((text) => `<text:p>${text}</text:p>`).join("")}</office:text></office:body></office:document>`;
  fs.writeFileSync(file("letter.fodt"), letter("Dear all", "the middle", "Yours"));
  await anna(...opened("letter.fodt"));
  await ben(...opened("letter.fodt"));
  const write = async (p, at, text) => {
    await p.goTo(at);
    for (const letter of text) p.key("page", letter);
    await p.frame();
  };
  await ben(write, "p3", "B");
  await anna(write, "p1", "A");
  await anna(saved);
  await ben(async (p) => p.until(() => p.notice(), "the notice"));
  check("paragraphs of both are kept", await ben(saved),
    "Saved letter.fodt on the server as ben, together with what anna saved");
  check("each where it was", says("letter.fodt", "ADear all", "the middle", "BYours"), [true, true, true]);
  await anna(async (p) => p.until(() => p.message().includes("ben saved it"), "anna has it"));
  await ben(write, "p2", "B");
  await anna(write, "p2", "A");
  await anna(saved);
  await ben(save);
  await ben(async (p) => p.until(() => p.questions(), "the question"));
  check("one paragraph changed by both is asked", await ben(async (p) => p.questions().map((q) => q.says)),
    [["Bthe middle", "Athe middle"]]);
  await ben(async (p) => {
    p.choose("theirs");
    p.submit("merge-form");
    await p.until(() => p.message().includes("nothing of yours"), "theirs");
  });
  check("taking theirs leaves the file", says("letter.fodt", "Athe middle", "Bthe middle"), [true, false]);

  console.log(failures === 0 ? "\nall merge checks passed" : `\n${failures} merge check(s) failed`);
  process.exit(failures === 0 ? 0 : 1);
}

process.on("unhandledRejection", (error) => {
  console.log(`FAIL ${error.message}`);
  process.exit(1);
});
