// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Who is saving: the name grind writes when asked for an author, and whether it writes no name
//! and no time at all (`doc/metadata.md`).

use std::ffi::OsString;

use crate::Settings;

/// What the settings `identity.name` and `identity.anonymous` come to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    /// The one set, else the account's.
    pub name: Option<String>,
    /// Saves and exports carry no name, no time and no machine's settings.
    pub anonymous: bool,
}

impl Person {
    #[must_use]
    pub fn of(settings: &Settings) -> Person {
        Person {
            name: settings.value("identity.name").map(str::to_owned),
            anonymous: settings.anonymous(),
        }
    }

    /// The identity this machine's person has remembered: what every window saves and exports
    /// by.
    #[must_use]
    pub fn remembered() -> Person {
        Person::of(&Settings::here())
    }

    /// The name to write as an author. `None` in anonymous mode, and when none is known.
    #[must_use]
    pub fn author(&self) -> Option<&str> {
        self.name.as_deref().filter(|_| !self.anonymous)
    }
}

/// The account's full name, from `/etc/passwd`: the GECOS field of `$USER`'s line.
pub(crate) fn account_name(var: impl Fn(&str) -> Option<OsString>) -> Option<String> {
    let user = var("USER").or_else(|| var("LOGNAME"))?;
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    gecos(&passwd, &user.to_string_lossy())
}

/// The full name `passwd` gives `user`: the GECOS field up to its first comma.
fn gecos(passwd: &str, user: &str) -> Option<String> {
    passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next()? == user).then_some(())?;
        let full = fields.nth(3)?.split(',').next()?.trim();
        (!full.is_empty()).then(|| full.to_owned())
    })
}

/// A moment in UTC, to the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Moment {
    /// What an anonymous save writes wherever a time is wanted: `SOURCE_DATE_EPOCH` when it is
    /// set (the reproducible-builds convention), else 2026-01-01.
    #[must_use]
    pub fn fixed(var: impl Fn(&str) -> Option<OsString>) -> Moment {
        var("SOURCE_DATE_EPOCH")
            .and_then(|v| v.to_str()?.trim().parse::<i64>().ok())
            .map_or(Moment::ANONYMOUS, Moment::from_unix)
    }

    const ANONYMOUS: Moment = Moment {
        year: 2026,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
    };

    /// The earliest moment a zip entry holds.
    const EPOCH: Moment = Moment {
        year: 1980,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
    };

    /// Seconds since 1970 as a civil date; before 1980 or past 9999 is clamped to those ends.
    #[must_use]
    pub fn from_unix(seconds: i64) -> Moment {
        let days = seconds.div_euclid(86_400);
        let time = seconds.rem_euclid(86_400);
        // Days to a proleptic Gregorian date, counted from 0000-03-01 in 400-year eras.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        if year < 1980 {
            return Moment::EPOCH;
        }
        let narrow = |n: i64| u8::try_from(n).unwrap_or(0);
        Moment {
            year: u16::try_from(year.min(9999)).unwrap_or(9999),
            month: narrow(month),
            day: narrow(day),
            hour: narrow(time / 3600),
            minute: narrow(time / 60 % 60),
            second: narrow(time % 60),
        }
    }

    /// An ODF date or date and time — `2024-05-06`, `2024-05-06T07:08:09.123` — to the second;
    /// a zone, if any, is ignored.
    #[must_use]
    pub fn parse(text: &str) -> Option<Moment> {
        let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<u16>().ok();
        let small = |range: std::ops::Range<usize>| u8::try_from(number(range)?).ok();
        let date = text.get(4..5) == Some("-") && text.get(7..8) == Some("-");
        let time = text.get(10..11) == Some("T");
        Some(Moment {
            year: number(0..4).filter(|_| date)?,
            month: small(5..7).filter(|m| (1..=12).contains(m))?,
            day: small(8..10).filter(|d| (1..=31).contains(d))?,
            hour: if time { small(11..13)? } else { 0 },
            minute: if time { small(14..16)? } else { 0 },
            second: if time { small(17..19).unwrap_or(0) } else { 0 },
        })
    }

    /// As ODF and XMP write a date and time: `1980-01-01T00:00:00`.
    #[must_use]
    pub fn iso(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_name_is_the_gecos_field_up_to_its_first_comma() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\n\
                      jane:x:1000:1000:Jane Example,Room 1,,:/home/jane:/bin/bash\n\
                      max:x:1001:1001::/home/max:/bin/sh\n";
        assert_eq!(gecos(passwd, "jane").as_deref(), Some("Jane Example"));
        assert_eq!(gecos(passwd, "max"), None);
        assert_eq!(gecos(passwd, "carol"), None);
    }

    #[test]
    fn a_person_is_who_the_settings_say() {
        let settings = Settings::of_text(
            "identity {\n    name \"Jane Example\"\n    anonymous on\n}\n",
            None,
            |_| false,
        );
        let person = Person::of(&settings);
        assert_eq!(person.name.as_deref(), Some("Jane Example"));
        assert!(person.anonymous);
    }

    #[test]
    fn an_anonymous_person_has_no_name_to_write() {
        let person = Person {
            name: Some("Jane".into()),
            anonymous: true,
        };
        assert_eq!(person.author(), None);
        let named = Person {
            anonymous: false,
            ..person
        };
        assert_eq!(named.author(), Some("Jane"));
    }

    #[test]
    fn the_fixed_moment_follows_source_date_epoch() {
        assert_eq!(Moment::fixed(|_| None).iso(), "2026-01-01T00:00:00");
        let set = |name: &str| (name == "SOURCE_DATE_EPOCH").then(|| "1764460800".into());
        assert_eq!(Moment::fixed(set).iso(), "2025-11-30T00:00:00");
        assert_eq!(
            Moment::from_unix(951_782_400 + 86_399).iso(),
            "2000-02-29T23:59:59"
        );
        assert_eq!(Moment::from_unix(0).iso(), "1980-01-01T00:00:00");
    }

    #[test]
    fn an_odf_date_is_read_to_the_second() {
        let read = |text| Moment::parse(text).map(|m| m.iso());
        assert_eq!(
            read("2024-05-06T07:08:09.123456789").as_deref(),
            Some("2024-05-06T07:08:09")
        );
        assert_eq!(read("2024-05-06").as_deref(), Some("2024-05-06T00:00:00"));
        assert_eq!(read("2024-13-06"), None);
        assert_eq!(read("May 6"), None);
        assert_eq!(read("2024-05x06"), None);
    }

    /// Across months, centuries and the leap day of a 400th year, against the civil calendar.
    #[test]
    fn seconds_since_1970_are_the_civil_date() {
        for (seconds, iso) in [
            (1_714_558_830, "2024-05-01T10:20:30"),
            (1_705_276_800, "2024-01-15T00:00:00"),
            (328_708_800, "1980-06-01T12:00:00"),
            (4_107_542_400, "2100-03-01T00:00:00"),
            (4_133_980_800, "2101-01-01T00:00:00"),
            (13_569_379_200, "2399-12-31T00:00:00"),
            (13_574_563_200, "2400-02-29T00:00:00"),
            (253_402_214_400, "9999-12-31T00:00:00"),
        ] {
            assert_eq!(Moment::from_unix(seconds).iso(), iso, "{seconds}");
        }
    }
}
