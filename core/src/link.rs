// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! **\[GENERIC\]** What may be done with an address a document names. grind fetches none
//! (`doc/local-only.md`): a shell hands one to the platform when a person asks for it.

/// Whether an address is the web's or a mail address, by its scheme in any case: what a shell hands
/// to the platform on a click. Anything else may start another program.
#[must_use]
pub fn is_web_or_mail(address: &str) -> bool {
    address.split_once(':').is_some_and(|(scheme, _)| {
        ["http", "https", "mailto"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_web_and_mail_are() {
        for address in [
            "https://example.org/a",
            "HTTP://example.org",
            "mailto:someone@example.org",
        ] {
            assert!(is_web_or_mail(address), "{address}");
        }
        for address in [
            "file:///etc/passwd",
            "smb://host/share",
            "javascript:x",
            "ms-settings:",
            "example.org",
            "",
        ] {
            assert!(!is_web_or_mail(address), "{address}");
        }
    }
}
