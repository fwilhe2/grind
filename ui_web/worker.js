// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

// Imports one large file away from the page (ui_web/src/opening.rs), in an instance of the
// page's own module. It answers null when it could not load, and the page then does the work.
import init, { import_in_worker } from "./grind_web.js";

onmessage = async ({ data: [language, name, bytes] }) => {
  try {
    await init();
  } catch {
    return postMessage(null);
  }
  try {
    const answer = import_in_worker(language, name, bytes);
    postMessage(answer, answer[1]?.buffer ? [answer[1].buffer] : []);
  } catch (error) {
    postMessage(`${name}: ${error}`);
  }
};
