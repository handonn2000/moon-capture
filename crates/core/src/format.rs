//! Times, sizes and numbers as people read them.

use jiff::ZonedDateTime;

use crate::locale::Locale;

/// A length such as `1 h 12 min`. Seconds are only shown when there is nothing else.
#[must_use]
pub fn length(ms: u64, locale: Locale) -> String {
    let (hours, minutes, seconds) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    let (h, m, s) = locale.pick(("h", "min", "s"), ("giờ", "phút", "giây"));
    match (hours, minutes) {
        (0, 0) => format!("{seconds} {s}"),
        (0, _) => format!("{minutes} {m}"),
        (_, 0) => format!("{hours} {h}"),
        _ => format!("{hours} {h} {minutes} {m}"),
    }
}

/// A position in a recording, such as `01:02:03`.
#[must_use]
pub fn clock(ms: u64) -> String {
    format!("{:02}:{:02}:{:02}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60)
}

/// A size such as `557 MB` or `1.4 GB`. Never says zero when there is something.
#[must_use]
pub fn size(bytes: u64, locale: Locale) -> String {
    if bytes < 1_000_000_000 {
        return format!("{} MB", bytes.div_ceil(1_000_000));
    }
    let tenths = (bytes + 50_000_000) / 100_000_000;
    format!("{}{}{} GB", tenths / 10, locale.pick('.', ','), tenths % 10)
}

/// A number with a mark after every three digits.
#[must_use]
pub fn count(number: usize, locale: Locale) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(locale.pick(',', '.'));
        }
        out.push(digit);
    }
    out
}

/// A day, such as `yesterday` or `23 Dec`, for the middle of a sentence.
#[must_use]
pub fn day(at: &ZonedDateTime, now: &ZonedDateTime, locale: Locale) -> String {
    let today = now.date();
    if at.date() == today {
        return locale.pick("today", "hôm nay").into();
    }
    if today.yesterday().is_ok_and(|yesterday| yesterday == at.date()) {
        return locale.pick("yesterday", "hôm qua").into();
    }
    let format = match (locale, at.year() == now.year()) {
        (Locale::En, true) => "%-d %b",
        (Locale::En, false) => "%-d %b %Y",
        (Locale::Vi, true) => "%-d/%-m",
        (Locale::Vi, false) => "%-d/%-m/%Y",
    };
    at.strftime(format).to_string()
}

/// A day and a time, such as `Yesterday 14:03`.
#[must_use]
pub fn moment(at: &ZonedDateTime, now: &ZonedDateTime, locale: Locale) -> String {
    let mut day = day(at, now, locale).chars().collect::<Vec<_>>();
    if let Some(first) = day.first_mut() {
        *first = first.to_uppercase().next().unwrap_or(*first);
    }
    format!("{} {}", day.into_iter().collect::<String>(), at.strftime("%H:%M"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths() {
        for (ms, en, vi) in [
            (4_900, "4 s", "4 giây"),
            (2_820_000, "47 min", "47 phút"),
            (3_600_000, "1 h", "1 giờ"),
            (4_330_000, "1 h 12 min", "1 giờ 12 phút"),
        ] {
            assert_eq!(
                (length(ms, Locale::En).as_str(), length(ms, Locale::Vi).as_str()),
                (en, vi)
            );
        }
        assert_eq!(clock(3_723_900), "01:02:03");
    }

    #[test]
    fn sizes_and_numbers() {
        assert_eq!(size(1, Locale::En), "1 MB");
        assert_eq!(size(556_900_000, Locale::Vi), "557 MB");
        assert_eq!(size(1_404_711_296, Locale::En), "1.4 GB");
        assert_eq!(size(1_960_000_000, Locale::Vi), "2,0 GB");
        assert_eq!(count(7, Locale::Vi), "7");
        assert_eq!(count(9_213, Locale::Vi), "9.213");
        assert_eq!(count(1_045_536, Locale::En), "1,045,536");
    }

    #[test]
    fn days() {
        let at = |text: &str| format!("{text}[Asia/Ho_Chi_Minh]").parse::<ZonedDateTime>().unwrap();
        let now = at("2026-12-25T00:30:00+07:00");
        for (time, en, vi) in [
            ("2026-12-25T00:05:00+07:00", "Today 00:05", "Hôm nay 00:05"),
            ("2026-12-24T14:03:00+07:00", "Yesterday 14:03", "Hôm qua 14:03"),
            ("2026-12-03T09:30:00+07:00", "3 Dec 09:30", "3/12 09:30"),
            ("2025-12-23T09:30:00+07:00", "23 Dec 2025 09:30", "23/12/2025 09:30"),
        ] {
            assert_eq!(moment(&at(time), &now, Locale::En), en);
            assert_eq!(moment(&at(time), &now, Locale::Vi), vi);
        }
    }
}
