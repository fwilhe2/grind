// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Markdown the tests read: every file of the repository, and one of everything.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Every Markdown file in the repository, found by walking it rather than listed, so a new one is
/// held too.
pub fn markdown_files() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if !name.starts_with('.') && !matches!(name.as_str(), "target" | "node_modules") {
                    walk(&path, out);
                }
            } else if grind_text::commonmark::is_markdown_name(&name) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(&root(), &mut out);
    out.sort();
    out
}

/// One of everything Markdown has.
pub const SAMPLE: &str = "\
---
title: Notes
---

# Notes

Some *words* and __strong__ ones, a [link][site] and <https://example.org>.
<b>Raw</b> HTML stays.

* one
* two
  * nested

3. three
4. four

- [ ] a task
- [x] done

> quoted
> words

<p align=\"center\">
  <img src=\"logo.png\" width=\"80\">
</p>

---

```rust
fn main() {}
```

| left | right |
|:-----|------:|
| 1    | 2     |

A note[^1].

[^1]: The note.

[site]: https://example.org/site
";
