// The time and size texts Recent and History show, worded as RecentStrip.qml's ago(),
// HistoryPage.qml's dateGroup() and tileTime(), and HistoryStore's fileSizeText.

use jiff::{Timestamp, ToSpan};
use unisic_i18n::{arg, tr};
// For the pages to read the clock with.
pub use jiff::Zoned;

/// Midnight `days` days back from `now`'s, by the calendar: a DST day is not 24 hours long.
fn day_start(now: &Zoned, days: i64) -> Timestamp {
    now.date()
        .checked_sub(days.days())
        .and_then(|d| d.to_zoned(now.time_zone().clone()))
        .map_or(Timestamp::MIN, |d| d.timestamp())
}

fn local(time: Timestamp, now: &Zoned) -> Zoned {
    time.to_zoned(now.time_zone().clone())
}

/// The month's name out of a list of twelve.
fn month<'a>(names: &'a str, t: &Zoned) -> &'a str {
    names.split(' ').nth(t.month() as usize - 1).unwrap_or_default()
}

/// "11 Jun 2025" in the app's language; an empty `year` is left out.
fn day(t: &Zoned, year: &str) -> String {
    let short = month(tr("Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec"), t);
    // Translators: day, short month, year. The year is first or last: it can be empty.
    arg(tr("%1 %2 %3"), &[&t.day(), &short, &year]).trim().to_owned()
}

/// Recent's age of a capture: "Just now", "5 min ago", "3 h ago", "Yesterday", a date.
pub fn ago(time: Timestamp, now: &Zoned) -> String {
    let mins = (now.timestamp().as_millisecond() - time.as_millisecond()).div_euclid(60_000);
    if mins < 1 {
        tr("Just now").into()
    } else if mins < 60 {
        arg(tr("%1 min ago"), &[&mins])
    } else if time >= day_start(now, 0) {
        arg(tr("%1 h ago"), &[&(mins / 60)])
    } else if time >= day_start(now, 1) {
        tr("Yesterday").into()
    } else {
        // QML's locale short date; one fixed form here, as History's.
        let t = local(time, now);
        day(&t, &t.year().to_string())
    }
}

/// The date heading over History's grid.
pub fn date_group(time: Timestamp, now: &Zoned) -> String {
    if time >= day_start(now, 0) {
        return tr("Today").into();
    } else if time >= day_start(now, 1) {
        return tr("Yesterday").into();
    } else if time >= day_start(now, 6) {
        return tr("Earlier this week").into();
    }
    let t = local(time, now);
    let name = month(tr("January February March April May June July August September October November December"), &t);
    // A year is spelled out only when it is not this one.
    if t.year() == now.year() { name.into() } else { format!("{name} {}", t.year()) }
}

/// A History tile's time, shorter the more recent: the heading has the date already.
pub fn tile_time(time: Timestamp, now: &Zoned) -> String {
    let t = local(time, now);
    let clock = t.strftime("%H:%M");
    if time >= day_start(now, 0) {
        clock.to_string()
    } else if time >= day_start(now, 1) {
        format!("{} {clock}", tr("Yesterday"))
    } else if t.year() == now.year() {
        format!("{} {clock}", day(&t, ""))
    } else {
        day(&t, &t.year().to_string())
    }
}

/// QLocale::formattedDataSize in IEC units, one decimal below 10 of a unit, none above.
pub fn size_text(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    let power = (bytes.ilog2() / 10).min(6);
    if power == 0 {
        return format!("{bytes} bytes");
    }
    let scaled = bytes as f64 / 1024f64.powi(power as i32);
    let unit = ["", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"][power as usize];
    format!("{scaled:.*} {unit}", if scaled < 10. { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Zoned {
        s.parse().unwrap()
    }

    #[test]
    fn groups_follow_local_midnights() {
        let now = at("2025-06-14T15:00[UTC]");
        let group = |s: &str| date_group(at(s).timestamp(), &now);
        assert_eq!(group("2025-06-14T00:00[UTC]"), "Today");
        assert_eq!(group("2025-06-13T23:59[UTC]"), "Yesterday");
        assert_eq!(group("2025-06-13T00:00[UTC]"), "Yesterday");
        assert_eq!(group("2025-06-08T00:00[UTC]"), "Earlier this week");
        assert_eq!(group("2025-06-07T23:59[UTC]"), "June");
        assert_eq!(group("2025-05-28T10:02[UTC]"), "May");
        assert_eq!(group("2024-12-31T10:00[UTC]"), "December 2024");
        // Midnight in the viewer's zone, not UTC's: 23:30 UTC is already the 14th in Warsaw.
        let warsaw = at("2025-06-14T15:00[Europe/Warsaw]");
        assert_eq!(date_group(at("2025-06-13T23:30[UTC]").timestamp(), &warsaw), "Today");
        // DST began on 30 March: the day before was 23 hours, so 24 hours back from
        // Monday's midnight is Saturday 23:00, still not Yesterday.
        let monday = at("2025-03-31T10:00[Europe/Warsaw]");
        assert_eq!(date_group(at("2025-03-29T23:30[Europe/Warsaw]").timestamp(), &monday), "Earlier this week");
        assert_eq!(date_group(at("2025-03-30T00:00[Europe/Warsaw]").timestamp(), &monday), "Yesterday");
    }

    #[test]
    fn times_shrink_as_they_get_recent() {
        let now = at("2025-06-14T15:00[UTC]");
        let tile = |s: &str| tile_time(at(s).timestamp(), &now);
        assert_eq!(tile("2025-06-14T09:05[UTC]"), "09:05");
        assert_eq!(tile("2025-06-13T22:47[UTC]"), "Yesterday 22:47");
        assert_eq!(tile("2025-06-11T16:20[UTC]"), "11 Jun 16:20");
        assert_eq!(tile("2024-06-11T16:20[UTC]"), "11 Jun 2024");
        assert_eq!(tile("2025-01-01T16:20[UTC]"), "1 Jan 16:20");
        assert_eq!(tile("2024-12-31T16:20[UTC]"), "31 Dec 2024");
        let ago = |s: &str| ago(at(s).timestamp(), &now);
        assert_eq!(ago("2025-06-14T14:59:01[UTC]"), "Just now");
        assert_eq!(ago("2025-06-14T15:01[UTC]"), "Just now");
        assert_eq!(ago("2025-06-14T14:46[UTC]"), "14 min ago");
        assert_eq!(ago("2025-06-14T10:59[UTC]"), "4 h ago");
        assert_eq!(ago("2025-06-13T01:00[UTC]"), "Yesterday");
        assert_eq!(ago("2025-06-12T23:00[UTC]"), "12 Jun 2025");
    }

    #[test]
    fn sizes_as_qt_words_them() {
        assert_eq!(size_text(0), "");
        // HistoryFilterTest::sizeText.
        assert_eq!(size_text(761), "761 bytes");
        assert_eq!(size_text(852_000), "832 KiB");
        assert_eq!(size_text(6_752_000), "6.4 MiB");
        assert_eq!(size_text(52_428_800), "50 MiB");
        assert_eq!(size_text(512), "512 bytes");
        assert_eq!(size_text(412 * 1024 + 300), "412 KiB");
        assert_eq!(size_text(1_258_291), "1.2 MiB");
        assert_eq!(size_text(48 * 1024 * 1024), "48 MiB");
        assert_eq!(size_text(1024 * 1024 * 1024 * 16 / 10), "1.6 GiB");
    }
}
