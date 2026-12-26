// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The commit, tree cleanliness and build date `core/build.rs` stamps in, formatted once for every
//! shell's `--version` and About.

/// The commit `HEAD` pointed at when this binary was built, `"unknown"` outside a git
/// checkout (a source tarball, say).
pub const COMMIT: &str = env!("GRIND_BUILD_COMMIT");

/// `"clean"` or `"dirty"` — whether `git status --porcelain` had anything to say — or
/// `"unknown"` where git could not answer.
pub(crate) const TREE: &str = env!("GRIND_BUILD_TREE");

/// UTC build timestamp, `YYYY-MM-DDTHH:MM:SSZ`.
pub const DATE: &str = env!("GRIND_BUILD_DATE");

/// `version` is the caller's own `CARGO_PKG_VERSION`. For a caller such as clap that prints its
/// own `name version` header; see [`describe`] for a standalone one.
#[must_use]
pub fn describe_version(version: &str) -> String {
    let profile = if cfg!(debug_assertions) {
        "debug build"
    } else {
        "release build"
    };
    format!("{version} ({profile})\ncommit: {COMMIT} ({TREE} git tree)\nbuilt:  {DATE}")
}

/// Like [`describe_version`], with a `name v` header of its own — for a standalone display
/// (an about dialog) with no other caller printing a header.
#[must_use]
pub fn describe(name: &str, version: &str) -> String {
    format!("{name} v{}", describe_version(version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_says_its_build_commit_and_date() {
        let text = describe("grind", "1.2.3");
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0] == "grind v1.2.3 (debug build)" || lines[0] == "grind v1.2.3 (release build)",
            "{text}"
        );
        assert_eq!(lines[1], format!("commit: {COMMIT} ({TREE} git tree)"));
        assert_eq!(lines[2], format!("built:  {DATE}"));
        assert_eq!(text, format!("grind v{}", describe_version("1.2.3")));
    }
}
