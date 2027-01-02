// SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

// What scripts/screenshots.sh has for the two shells with no window of their own: pictures of pages
// and of terminals, each in a small window, taken in a headless Firefox that Node drives.
//
//   node photograph.mjs light|dark OUT WORK web  NAME TITLE URL WORDS
//   node photograph.mjs light|dark OUT WORK term NAME TITLE SCREEN
//
// Any number of pictures follow each other. `web` waits until the page shows WORDS and stands still.
// SCREEN is what `tmux capture-pane -e -p -N` wrote.

import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const [scheme, out, work, ...args] = process.argv.slice(2);
const dark = scheme === "dark";
const pause = (ms) => new Promise((done) => setTimeout(done, ms));

/** How big the windows are, in points that are two pixels each; a terminal is as high as its rows. */
const TERM_WIDE = 1024;
const WEB = { wide: 1140, high: 760 };
const BAR = 40;

// --- Firefox, over WebDriver BiDi -------------------------------------------------------------

async function firefox() {
  const profile = join(work, `photograph-${scheme}`);
  mkdirSync(profile, { recursive: true });
  const settings = {
    "layout.css.prefers-color-scheme.content-override": dark ? 0 : 1,
    "ui.prefersReducedMotion": 1,
    "ui.caretBlinkTime": 0,
    "intl.accept_languages": "en-US",
    "browser.shell.checkDefaultBrowser": false,
    "datareporting.policy.dataSubmissionEnabled": false,
    "app.normandy.enabled": false,
  };
  const lines = Object.entries(settings).map(
    ([name, value]) => `user_pref(${JSON.stringify(name)}, ${JSON.stringify(value)});\n`,
  );
  writeFileSync(join(profile, "user.js"), lines.join(""));
  const child = spawn(
    "firefox",
    ["--headless", "--no-remote", "--profile", profile, "--remote-debugging-port", "0"],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  process.on("exit", () => child.kill());
  const address = await new Promise((found, failed) => {
    let said = "";
    child.stderr.on("data", (part) => {
      said += part;
      const at = /WebDriver BiDi listening on (ws:\S+)/.exec(said);
      if (at) found(at[1]);
    });
    child.on("error", failed);
    child.on("exit", () => failed(new Error(`firefox ended: ${said}`)));
  });

  const socket = new WebSocket(`${address}/session`);
  await new Promise((open, failed) => {
    socket.onopen = open;
    socket.onerror = () => failed(new Error("firefox does not answer"));
  });
  const waiting = new Map();
  socket.onmessage = ({ data }) => {
    const answer = JSON.parse(data);
    const [done, failed] = waiting.get(answer.id) ?? [];
    waiting.delete(answer.id);
    if (answer.type === "error") failed?.(new Error(`${answer.error}: ${answer.message}`));
    else done?.(answer.result);
  };
  let last = 0;
  const ask = (method, params) =>
    new Promise((done, failed) => {
      last += 1;
      waiting.set(last, [done, failed]);
      socket.send(JSON.stringify({ id: last, method, params }));
    });
  await ask("session.new", { capabilities: {} });
  const { contexts } = await ask("browsingContext.getTree", {});
  return { ask, context: contexts[0].context, close: () => child.kill() };
}

async function open({ ask, context }, url, width, height) {
  await ask("browsingContext.setViewport", {
    context,
    viewport: { width, height },
    devicePixelRatio: 2,
  });
  await ask("browsingContext.navigate", { context, url, wait: "complete" });
}

const shot = async ({ ask, context }) =>
  (await ask("browsingContext.captureScreenshot", { context })).data;

async function value({ ask, context }, expression) {
  const answer = await ask("script.evaluate", {
    expression,
    target: { context },
    awaitPromise: true,
  });
  if (answer.type !== "success") throw new Error(answer.exceptionDetails.text);
  return answer.result.value;
}

/** The page's picture once it says `words` and three in a row are the same. */
async function settled(browser, words) {
  const says = `document.body.innerText.includes(${JSON.stringify(words)})`;
  let same = 0;
  let before = "";
  for (let tries = 0; tries < 120; tries += 1) {
    await pause(250);
    if (!(await value(browser, says))) continue;
    const now = await shot(browser);
    same = now === before ? same + 1 : 0;
    before = now;
    if (same === 2) return now;
  }
  throw new Error(`the page never showed “${words}” and stood still`);
}

// --- a terminal's screen ----------------------------------------------------------------------

/** Black, red, green, yellow, blue, magenta, cyan and white, then the same bright. */
const THEMES = {
  light: {
    ink: "#2e3436",
    ground: "#ffffff",
    colors:
      "#241f31 #c01c28 #1f7a45 #8a5a00 #1c5fb8 #813d9c #0f7c85 #deddda " +
      "#77767b #d2202e #26894f #a86a00 #3b82e0 #9141ac #158c96 #f6f5f4",
  },
  dark: {
    ink: "#e6e6e6",
    ground: "#1e1e20",
    colors:
      "#2b2b30 #ed6a6f #57c785 #e5b94e #3f79cf #c07fd6 #4fb9c4 #cfcfd2 " +
      "#85858d #ff8a8e #7fdca4 #f5d27a #78aeff #d9a3ea #7ad6df #ffffff",
  },
};
const CELL = { wide: 8.4, high: 16, size: 14 };

function palette(theme, number) {
  const own = theme.colors.split(" ");
  if (number < 16) return own[number];
  if (number >= 232) return `rgb(${Array(3).fill(8 + (number - 232) * 10)})`;
  const level = (n) => (n ? 55 + n * 40 : 0);
  const at = number - 16;
  return `rgb(${[Math.floor(at / 36), Math.floor(at / 6) % 6, at % 6].map(level)})`;
}

/** What a `CSI … m` changes of how the text after it looks. */
function restyle(look, codes, theme) {
  const all = codes.split(";").map((code) => Number.parseInt(code || "0", 10));
  for (let i = 0; i < all.length; i += 1) {
    const code = all[i];
    const color = () => {
      if (all[i + 1] === 5) {
        i += 2;
        return palette(theme, all[i]);
      }
      i += 4;
      return `rgb(${all.slice(i - 2, i + 1)})`;
    };
    if (code === 0) for (const key of Object.keys(look)) delete look[key];
    else if (code === 1) look.bold = true;
    else if (code === 2) look.dim = true;
    else if (code === 3) look.italic = true;
    else if (code === 4) look.under = true;
    else if (code === 7) look.reverse = true;
    else if (code === 9) look.through = true;
    else if (code === 22) look.bold = look.dim = false;
    else if (code === 23) look.italic = false;
    else if (code === 24) look.under = false;
    else if (code === 27) look.reverse = false;
    else if (code === 29) look.through = false;
    else if (code >= 30 && code <= 37) look.ink = palette(theme, code - 30);
    else if (code === 38) look.ink = color();
    else if (code === 39) delete look.ink;
    else if (code >= 40 && code <= 47) look.ground = palette(theme, code - 40);
    else if (code === 48) look.ground = color();
    else if (code === 49) delete look.ground;
    else if (code >= 90 && code <= 97) look.ink = palette(theme, code - 82);
    else if (code >= 100 && code <= 107) look.ground = palette(theme, code - 92);
    else throw new Error(`no picture of the terminal's code ${code}`);
  }
}

const escaped = (text) =>
  text.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

/** Which ways the lines a table is drawn with go: up, down, left and right. */
const LINES = {
  "─": "lr", "│": "ud", "┌": "dr", "┐": "dl", "└": "ur", "┘": "ul",
  "├": "udr", "┤": "udl", "┬": "dlr", "┴": "ulr", "┼": "udlr",
};

/** A line drawn to the edges of its box, where a font's may end short of the next row's. */
function lined(ways) {
  const [x, y] = [CELL.wide / 2, CELL.high / 2];
  const to = { u: `V0`, d: `V${CELL.high}`, l: `H0`, r: `H${CELL.wide + 0.1}` };
  const path = [...ways].map((way) => `M${x} ${y}${to[way]}`).join("");
  return `<svg width="${CELL.wide + 0.1}" height="${CELL.high}"><path d="${path}" stroke="currentColor" stroke-linecap="square"/></svg>`;
}

/** The screen as HTML: every character in a box of its own place, so that a font's widths do not tell. */
function terminal(screen, theme) {
  const cells = [];
  const look = {};
  screen.split("\n").forEach((line, row) => {
    let col = 0;
    for (const [, codes, char] of line.matchAll(/\x1b\[([\d;]*)m|([^\x1b])/gu)) {
      if (codes !== undefined) {
        restyle(look, codes, theme);
        continue;
      }
      let [ink, ground] = [look.ink ?? theme.ink, look.ground ?? theme.ground];
      if (look.reverse) [ink, ground] = [ground, ink];
      const style = [
        `left:${(col * CELL.wide).toFixed(1)}px;top:${row * CELL.high}px`,
        `color:${ink}`,
        ground === theme.ground ? "" : `background:${ground}`,
        look.bold ? "font-weight:bold" : "",
        look.italic ? "font-style:italic" : "",
        look.dim ? "opacity:.6" : "",
        look.under ? "text-decoration:underline" : look.through ? "text-decoration:line-through" : "",
      ];
      if (char !== " " || ground !== theme.ground || look.under || look.through) {
        cells.push(`<i style="${style.filter(Boolean).join(";")}">${char in LINES ? lined(LINES[char]) : escaped(char)}</i>`);
      }
      col += 1;
    }
  });
  const fonts = join(here, "../../print/fonts");
  const faces = [
    ["Regular", "normal", "normal"],
    ["Bold", "bold", "normal"],
    ["Italic", "normal", "italic"],
    ["BoldItalic", "bold", "italic"],
  ].map(
    ([file, weight, style]) =>
      `@font-face{font-family:T;font-weight:${weight};font-style:${style};` +
      `src:url(${pathToFileURL(join(fonts, `LiberationMono-${file}.ttf`))})}`,
  );
  return `<style>${faces.join("")}
    .term{position:relative;margin:8px;font:${CELL.size}px/${CELL.high}px T}
    .term svg{display:block}
    .term i{position:absolute;width:${CELL.wide + 0.1}px;height:${CELL.high}px;white-space:pre;font-style:normal;overflow:hidden}
    </style><div class="term">${cells.join("")}</div>`;
}

// --- the window round it ----------------------------------------------------------------------

function framed(title, address, body, ground) {
  const [bar, ink, field, line] = dark
    ? ["#2f2f33", "#e4e4e6", "#1f1f22", "#111113"]
    : ["#ebebed", "#2e2e32", "#ffffff", "#d0d0d4"];
  const icon = (path) =>
    `<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round">${path}</svg>`;
  const middle = address
    ? `<nav>${icon('<path d="M10 3 5 8l5 5"/>')}${icon('<path d="m6 3 5 5-5 5"/>')}${icon('<path d="M13 8a5 5 0 1 1-1.5-3.5M12 2v3H9"/>')}</nav><div class="address">${escaped(title)}</div>`
    : `<b>${escaped(title)}</b>`;
  return `<!doctype html><meta charset="utf-8"><style>
    body{margin:0;background:${ground};color:${ink};font:14px "Noto Sans",Cantarell,sans-serif}
    header{position:relative;box-sizing:border-box;height:${BAR}px;background:${bar};border-bottom:1px solid ${line};display:flex;align-items:center;justify-content:center}
    nav{position:absolute;left:14px;display:flex;gap:16px}
    .address{width:56%;padding:4px 14px;border-radius:8px;background:${field};text-align:center}
    .close{position:absolute;right:14px;display:flex;gap:14px}
    img{display:block;width:100%}
    </style><header>${middle}<div class="close">${icon('<path d="M4 11h8"/>')}${icon('<path d="M4 4h8v8H4z"/>')}${icon('<path d="m4 4 8 8M12 4l-8 8"/>')}</div></header>${body}`;
}

/** The framed page's picture with a window's round corners, nothing behind them. */
async function photograph(browser, html, wide, height, name) {
  const page = join(work, `${name}-${scheme}.html`);
  writeFileSync(page, html);
  await open(browser, pathToFileURL(page).href, wide, height);
  await value(browser, "document.fonts.ready.then(() => true)");
  const square = await shot(browser);
  const round = await value(
    browser,
    `(async () => {
      const image = new Image();
      image.src = "data:image/png;base64,${square}";
      await image.decode();
      const canvas = document.createElement("canvas");
      [canvas.width, canvas.height] = [image.width, image.height];
      const pen = canvas.getContext("2d");
      pen.roundRect(0, 0, image.width, image.height, 24);
      pen.clip();
      pen.drawImage(image, 0, 0);
      return canvas.toDataURL("image/png").split(",")[1];
    })()`,
  );
  const file = join(out, `${name}${dark ? "-dark" : ""}.png`);
  writeFileSync(file, Buffer.from(round, "base64"));
}

const browser = await firefox();
try {
  while (args.length > 0) {
    const [kind, name, title] = args.splice(0, 3);
    if (kind === "web") {
      const [url, words] = args.splice(0, 2);
      await open(browser, url, WEB.wide, WEB.high - BAR);
      const page = await settled(browser, words);
      const body = `<img src="data:image/png;base64,${page}">`;
      await photograph(browser, framed(title, true, body, "#fff"), WEB.wide, WEB.high, name);
    } else if (kind === "term") {
      const [screen] = args.splice(0, 1);
      const theme = THEMES[scheme];
      const text = readFileSync(screen, "utf8").replace(/\n$/, "");
      const rows = text.split("\n").length;
      const html = framed(title, false, terminal(text, theme), theme.ground);
      await photograph(browser, html, TERM_WIDE, BAR + 16 + rows * CELL.high, name);
    } else {
      throw new Error(`what is ${kind}?`);
    }
  }
} finally {
  browser.close();
}
process.exit(0);
