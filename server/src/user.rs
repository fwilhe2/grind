// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Who a request comes from, as the reverse proxy says in the header `--user-header` names
//! (`doc/server.md` §5).

use crate::http::Request;

/// The longest name taken, in characters.
const LONGEST: usize = 200;

/// A name fit to be a commit's author.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct User(String);

impl User {
    /// The user `header` names, or why it names none. Nothing is cleaned: a value git would
    /// change or misread is refused.
    pub(crate) fn of(request: &Request, header: &str) -> Result<User, String> {
        let mut values = request
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case(header))
            .map(|(_, value)| value.trim_matches([' ', '\t']));
        let value = values
            .next()
            .ok_or_else(|| format!("no {header} header: this request did not pass the login"))?;
        // A proxy that adds its header beside the client's own leaves it open which is the login's.
        if values.next().is_some() {
            return Err(format!("the {header} header came more than once"));
        }
        // Git takes the punctuation off both ends of a name, and refuses one of nothing else.
        if !value.contains(char::is_alphanumeric) {
            return Err(format!("the {header} header names nobody"));
        }
        if value.contains(|c: char| c.is_control() || matches!(c, '<' | '>')) {
            return Err(format!(
                "the {header} header has a character no name may have"
            ));
        }
        if value.chars().count() > LONGEST {
            return Err(format!("the {header} header is too long for a name"));
        }
        Ok(User(value.to_owned()))
    }

    pub(crate) fn name(&self) -> &str {
        &self.0
    }

    /// `Name <email>`, as `git commit --author` takes it.
    pub(crate) fn author(&self) -> String {
        let name = &self.0;
        if is_address(name) {
            format!("{name} <{name}>")
        } else {
            format!("{name} <{name}@grind-serve.invalid>")
        }
    }
}

fn is_address(text: &str) -> bool {
    text.split_once('@')
        .is_some_and(|(user, host)| !user.is_empty() && !host.is_empty() && !host.contains('@'))
        && !text.contains(char::is_whitespace)
}

/// Whether `header` can carry a user: the name of a header, and none that carries a password or a
/// session, which would end up in the history.
pub(crate) fn check_header(header: &str) -> Result<(), String> {
    let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    if header.is_empty() || !header.bytes().all(token) {
        return Err(format!("{header:?} is not the name of a header"));
    }
    if ["Authorization", "Proxy-Authorization", "Cookie"]
        .iter()
        .any(|secret| header.eq_ignore_ascii_case(secret))
    {
        return Err(format!(
            "{header} carries a secret, not a name: use the header your proxy puts the user in"
        ));
    }
    Ok(())
}
