//! Tiny shared display formatters — ONE home for the duration/clock strings so the same value
//! can't render differently across screens (the "2 hr 15 min" vs "2h 15m" vs "0 hr 45 min"
//! drift this replaces).

pub(crate) fn converts_on_server() -> &'static str { crate::i18n::msg::core_converts_on_server() }

/// Compact duration for meta lines — "2h 15m" / "45m" (Info card tags, player HUD context).
pub(crate) fn dur_short(ms: i64) -> String {
    let mins = (ms / 60_000).max(0);
    let (h, m) = (mins / 60, mins % 60);
    if h > 0 {
        crate::i18n::msg::core_duration_short_hours(h, m)
    } else {
        crate::i18n::msg::core_duration_short_minutes(m)
    }
}

/// **Seconds-scale duration** — "4.5 s" / "12 s". The two formatters above are minute-scale and
/// round a fifteen-second interval to "0m", which is a read-out saying nothing; this is for the
/// short spans the diagnostics panel reports (an Original shortfall's elapsed time, N13).
///
/// One decimal below ten seconds and none above, because the interesting distinctions are at the
/// bottom of the range — the difference between 2 s and 4.5 s of shortfall is a decision, and the
/// difference between 40 s and 41 s is not.
pub(crate) fn secs_short(ms: i64) -> String {
    let ms = ms.max(0);
    if ms < 10_000 {
        crate::i18n::msg::core_seconds(&crate::i18n::current().decimal(ms / 100, 1))
    } else {
        crate::i18n::msg::core_seconds(&crate::i18n::current().number(ms / 1_000))
    }
}

#[cfg(test)]
#[test]
fn seconds_scale_durations_keep_the_distinctions_that_matter() {
    assert_eq!(secs_short(0), "0.0 s");
    assert_eq!(secs_short(4_500), "4.5 s");
    assert_eq!(secs_short(9_999), "9.9 s");
    assert_eq!(secs_short(12_000), "12 s");
    // Negative is not a duration; it reads as none rather than as a minus sign on screen.
    assert_eq!(secs_short(-1), "0.0 s");
}

/// Spelled-out duration — "2 hr 15 min" / "45 min" (detail hero + About "Run Time").
pub(crate) fn dur_long(ms: i64) -> String {
    let mins = (ms / 60_000).max(0);
    let (h, m) = (mins / 60, mins % 60);
    if h > 0 {
        crate::i18n::msg::core_duration_long_hours(h, m)
    } else {
        crate::i18n::msg::core_duration_long_minutes(m)
    }
}

/// Time-remaining for a Continue-Watching item — "8 min left" / "1 hr 2 min left" (rounded up to
/// the next whole minute, floored at 1). `remaining_ms` is duration − viewOffset.
pub(crate) fn time_left(remaining_ms: i64) -> String {
    let mins = ((remaining_ms + 59_999) / 60_000).max(1);
    let (h, m) = (mins / 60, mins % 60);
    if h > 0 {
        crate::i18n::msg::core_time_left_hours(h, m)
    } else {
        crate::i18n::msg::core_time_left_minutes(m)
    }
}

/// **The wall clock**, minutes past midnight in the television's own timezone, or `None` when the
/// platform cannot resolve it. `localtime_r` rather than a UTC subtraction, exactly as the idle
/// screen's clock and the top bar's are: a living-room clock that ignores the household's offset is
/// simply wrong.
///
/// It is read LIVE, and that is why [`ends_at`]'s caller must size its run from a fixed sample
/// rather than from the string it draws: a recording's measurement keys ARE the text, so a live
/// clock in a key would miss on every replay of the same recording.
pub(crate) fn wall_minutes() -> Option<i32> {
    let mut now: libc::time_t = 0;
    // SAFETY: `time` writes a caller-owned value and reads no memory of ours.
    if unsafe { libc::time(&mut now) } == -1 {
        return None;
    }
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `localtime_r` fills the caller-owned `tm` from `now`.
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        // No zone data: the epoch's own UTC hour and minute are the honest fallback.
        return Some((now.rem_euclid(86_400) / 60) as i32);
    }
    Some(tm.tm_hour as i32 * 60 + tm.tm_min as i32)
}

/// `"23:40"` from minutes past midnight, wrapping past midnight — a WALL CLOCK, not a duration, so
/// [`clock`] (which counts elapsed time and drops the hour's leading zero) is the wrong formatter.
pub(crate) fn wall_clock(minutes: i32) -> String {
    let m = minutes.rem_euclid(24 * 60);
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// The wall-clock time a film of `dur_ms` starting at `now_min` (minutes past midnight) would end:
/// `"ends 23:40"`'s own time. The duration is rounded DOWN to whole minutes, which is what a person
/// plans with, and the sum wraps, so a film started at 23:00 for two hours ends `01:00`.
pub(crate) fn ends_at(now_min: i32, dur_ms: i64) -> String {
    let mins = i64::from(now_min) + dur_ms.max(0) / 60_000;
    wall_clock((mins.rem_euclid(24 * 60)) as i32)
}

/// Playback clock — "1:23:45" past the hour, else "3:45" (scrubber clocks, chapter stamps).
pub(crate) fn clock(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

/// The memo behind [`episode_address`] — a per-thread render cache, the same shape as
/// `text::FittedLines`. The address is a pure function of `(season, index)` and the CURRENT
/// language, so it is cached on that triple: a hit clones the stored `Rc` (a refcount bump, no
/// allocation) instead of rebuilding the `Vec`, the two i18n strings and the join every frame.
///
/// The LANGUAGE is part of the key because the same numbers must read differently per catalog,
/// and tests resolve the locale PER THREAD (`i18n::language_on_this_thread_for_test`) — a
/// language-less memo would hand a Be-reading test the En address a previous test cached. The
/// pseudo locale is its own `Language` variant, so expanded `[!! … !!]` labels cannot collide
/// with English either. `512` is the same ceiling `FittedLines` keeps; a screen's live addresses
/// are dozens, so it only bounds a session that browses thousands of episodes.
#[derive(Default)]
struct AddressMemo {
    entries: std::collections::HashMap<(i64, i64, crate::i18n::Language), std::rc::Rc<str>>,
}

thread_local! {
    static ADDRESS_MEMO: std::cell::RefCell<AddressMemo> = Default::default();
}

/// An episode's ADDRESS inside its show — `"S2, E3"`, with no title. The detail page's hero meta
/// line draws it bare (the title band above it already IS the episode's name, so repeating it there
/// would be the one line on the page that says nothing new), and [`episode_kicker`] is this plus the
/// title. It lives here rather than as a `format!` beside its one caller because the two spellings
/// have to stay one vocabulary: a page that said "S2, E3" while the HUD said "S2E3" for the same
/// leaf is exactly the drift this module exists to prevent, and nothing but shared code enforces it.
/// **An episode's ADDRESS — `S1 · E3`** — the identifier printed inside a still's artwork.
///
/// `Library Screens.dc.html` E is why it is the printed line rather than the episode's name: "four
/// tiles of one show differ only by number, so the number cannot be the thing behind focus. The
/// episode's *name* can: it distinguishes nothing until you have already picked a tile."
///
/// **Both parts are optional and the separator comes from what is PRESENT**, because a server that
/// sent no season or episode index is an ordinary answer here rather than a broken one — a specials
/// folder, a date-numbered series, an item mid-scan. With neither it is empty and the caller draws
/// nothing, not a line of leftover dots.
///
/// The MIDDOT is what separates this from [`episode_ordinal`]'s `S1, E3`, and the two are kept
/// apart deliberately: this one is a printed mark on artwork, sized and inked as its own line,
/// while the ordinal is a run inside sentences elsewhere in the app.
pub(crate) fn episode_address(season: i64, index: i64) -> std::rc::Rc<str> {
    let key = (season, index, crate::i18n::current().language());
    ADDRESS_MEMO.with(|slot| {
        let mut memo = slot.borrow_mut();
        if let Some(hit) = memo.entries.get(&key) {
            std::rc::Rc::clone(hit)
        } else {
            let mut parts: Vec<String> = Vec::new();
            if season > 0 {
                parts.push(crate::i18n::msg::core_season(season));
            }
            if index > 0 {
                parts.push(crate::i18n::msg::core_episode(index));
            }
            let built: std::rc::Rc<str> = std::rc::Rc::from(parts.join(" \u{b7} "));
            if memo.entries.len() >= 512 {
                memo.entries.clear();
            }
            memo.entries.insert(key, std::rc::Rc::clone(&built));
            built
        }
    })
}

/// A collection's size — `"1 item"`, `"12 items"`. ONE formatter for the collection page's meta
/// line and every collection tile's caption, so the two cannot count one collection two ways.
pub(crate) fn item_count(n: i64) -> String {
    crate::i18n::msg::browse_search_items(n)
}

pub(crate) fn episode_ordinal(season: i64, index: i64) -> String {
    crate::i18n::msg::core_episode_ordinal(index, season)
}

/// The source attribution — `"Shared by friend"` — or `None` when there is nobody to credit.
///
/// **This is the WORDS and not the RULE.** `handle` arrives already decided:
/// `server::servers::owner_credit` is the one place that says whether a server is credited to
/// anybody, `server::ServerFacts::handle` is where its answer rests, and every caller here reads
/// that field. So an empty handle does not mean "an owned server" — it means *our own server, or
/// the household's server whichever profile is watching, or a share the account service has not
/// named*, and this function must never grow a second opinion about which of those it is. The
/// field it reads used to be the raw `sourceTitle` the account service advertised, which is how
/// the app came to tell a
/// managed user that their own house's library was "Shared by" the person who pays for it.
///
/// `None` rather than an empty `String`, because ABSENCE is what the design specifies: no
/// separator, no empty run, no draw call. Both call sites were hand-rolling that guard.
///
/// ONE formatter for the same reason [`episode_kicker`] is one: this phrase is drawn by the hero's
/// meta line, the detail page's facts row and (with a sentence after it) the Library's failure
/// read-out. It was written twice with two different empty-handle behaviours and interpolated a
/// third time inline — exactly the drift this module exists to prevent.
pub(crate) fn shared_by(handle: &str) -> Option<String> {
    (!handle.is_empty()).then(|| crate::i18n::msg::core_shared_by(handle))
}

/// The episode kicker — `"S2, E3 · Laura"`, the [`episode_ordinal`] with the episode's title after
/// it. ONE formatter, because this string is drawn by the transport HUD (the now-playing item), the
/// route's pre-roll ctx line and the Up Next caption, and the whole point of the last two is that
/// they read identically to the first. It was three separate literals before, with nothing keeping
/// them in step.
pub(crate) fn episode_kicker(season: i64, index: i64, title: &str) -> String {
    format!("{} \u{b7} {title}", episode_ordinal(season, index))
}

/// The media badge for a video version — `"4K"` / `"1080p"` / `"SD"`, or None when the item has no
/// video (a show container, a music item, an unparsed response).
///
/// `res` is the server's `Media.videoResolution` and is PREFERRED over the frame size, because the
/// size is the STORED one: a 2.35:1 1080p film is 1918x802 on the dev server, and a height rule
/// would badge it 720p. Verified values are `"4k"`, `"1080"`, `"720"`, `"576"`, `"sd"`, and the
/// server sends every one of them as a numeric-looking STRING, which is exactly the shape it maps.
/// `width`/`height` are only the fallback for a version that omits the class.
pub(crate) fn resolution(res: &str, width: i64, height: i64) -> Option<String> {
    let r = res.trim().to_ascii_lowercase();
    if !r.is_empty() {
        // "4k"/"8k" are already the badge; a bare number is a scan-line count ("1080" → "1080p");
        // anything else (e.g. "sd") is a class name and reads as itself, upper-cased.
        return Some(match r.as_str() {
            _ if r.chars().all(|c| c.is_ascii_digit()) => format!("{r}p"),
            _ => r.to_ascii_uppercase(),
        });
    }
    // No class: fall back to the frame WIDTH, which (unlike height) is constant across aspect
    // ratios. Thresholds sit below each nominal width (3840/2560/1920/1280/1024) so a cropped or
    // anamorphic frame still lands in its own class, and the buckets are the SAME vocabulary the
    // class path emits — the two paths must not disagree about the same file.
    // saturating: these are wire values via the lenient `de_i64`, so a garbage 19-digit height
    // must not overflow (a debug-build panic, a silently wrapped badge in release)
    let w = if width > 0 {
        width
    } else {
        height.saturating_mul(16) / 9
    };
    Some(match w {
        w if w <= 0 => return None,
        w if w >= 3000 => "4K".to_string(),
        w if w >= 2400 => "1440p".to_string(),
        w if w >= 1700 => "1080p".to_string(),
        w if w >= 1100 => "720p".to_string(),
        w if w >= 900 => "576p".to_string(),
        _ => "SD".to_string(),
    })
}

/// **The dynamic-range badge beside the resolution** — `HDR10`, `HDR10+`, `HLG`, `DV` — or `None`
/// for an ordinary SDR picture, which badges nothing rather than saying `SDR`.
///
/// `range` is the server's `VideoRangeType` verbatim ([`crate::metadata::Detail::video_range`]) and
/// is PREFERRED over `hdr`, because the bool only answers "is it HDR at all" and the badge has to
/// say WHICH — `HDR10` is what the reference's meta row writes, not a generic `HDR`. `hdr` is the
/// fallback for a reply recorded before the string was stored: it still knows the picture is HDR,
/// just not what kind, so the badge degrades to `HDR` rather than vanishing.
///
/// Dolby Vision reads as `DV` whatever its base layer is (`DOVIWithHDR10`, `DOVIWithSDR`,
/// `DOVIWithHLG`): the base layer is a fallback for players that cannot do DV, and this one can,
/// so what gets drawn is what gets played. Not translated, for the reason `4K` is not: these are
/// the formats' own names, identical in every language, and the same is true in Jellyfin's clients.
pub(crate) fn dynamic_range(range: &str, hdr: bool) -> Option<&'static str> {
    let r = range.trim().to_ascii_uppercase();
    if r.starts_with("DOVI") {
        return Some("DV");
    }
    Some(match r.as_str() {
        "SDR" => return None,
        "HDR10" => "HDR10",
        "HDR10PLUS" => "HDR10+",
        "HLG" => "HLG",
        // No string at all: an older record, or a server that named no range. The bool is all that
        // is left, and a false one is an SDR picture with nothing to say.
        "" => return hdr.then_some("HDR"),
        // A range the server named and we do not know yet. It is not SDR (that arm returned), so the
        // picture IS HDR: say the part that is certain instead of inventing the spelling.
        _ => "HDR",
    })
}

#[cfg(test)]
mod tests {
    use super::{dynamic_range, episode_address, resolution};

    /// The badge has to name WHICH HDR, because that is what the meta row says (`4K . HDR10`). The
    /// bool is only the fallback for a reply recorded before the range string was stored.
    #[test]
    fn dynamic_range_names_the_kind_of_hdr_and_stays_quiet_on_sdr() {
        // verified against `dovi_from_range`'s own list of server spellings
        assert_eq!(dynamic_range("HDR10", true), Some("HDR10"));
        assert_eq!(dynamic_range("HDR10Plus", true), Some("HDR10+"));
        assert_eq!(dynamic_range("HLG", true), Some("HLG"));
        assert_eq!(dynamic_range("hdr10", true), Some("HDR10")); // case-insensitive, like the class
        // An SDR picture badges NOTHING. Saying `SDR` would put a tag on every ordinary film, which
        // is a tag that distinguishes nothing.
        assert_eq!(dynamic_range("SDR", false), None);
        assert_eq!(dynamic_range("", false), None);
        // Dolby Vision reads as DV whatever its base layer is: the base is the fallback for players
        // that cannot do DV, and the badge states what this one will actually show.
        for dv in ["DOVI", "DOVIWithHDR10", "DOVIWithSDR", "DOVIWithHLG", "doviwithhdr10"] {
            assert_eq!(dynamic_range(dv, true), Some("DV"), "{dv}");
        }
        // A reply recorded before `video_range` existed still knows the picture is HDR, just not
        // which. It degrades to `HDR` rather than losing the badge.
        assert_eq!(dynamic_range("", true), Some("HDR"));
        // A range the server names and we have never seen. It already failed the SDR arm, so the
        // picture IS HDR; the certain half is said and the spelling is not invented.
        assert_eq!(dynamic_range("HDR12Ultra", true), Some("HDR"));
        // `hdr` NEVER overrides a named range: a server that says SDR with a stale bool is still SDR.
        assert_eq!(dynamic_range("SDR", true), None);
    }

    /// The mapping is fed the server's own values, and it string-encodes them, including the ones
    /// that look like integers ("1080"), which is the case that must come out as "1080p" and not
    /// as a number or an empty badge.
    #[test]
    fn resolution_labels_server_string_encoded_classes() {
        // verified live on the dev server: every videoResolution is a JSON string
        assert_eq!(resolution("4k", 3840, 2160).as_deref(), Some("4K"));
        assert_eq!(resolution("1080", 1920, 1080).as_deref(), Some("1080p"));
        assert_eq!(resolution("720", 1280, 720).as_deref(), Some("720p"));
        assert_eq!(resolution("576", 1024, 576).as_deref(), Some("576p"));
        assert_eq!(resolution("sd", 826, 452).as_deref(), Some("SD"));
        // whitespace/casing from the wire must not produce a second spelling of a badge
        assert_eq!(resolution(" 4K ", 0, 0).as_deref(), Some("4K"));
        // the class WINS over the frame size: a 2.35:1 1080p film is 1918x802 (a height rule
        // would call it 720p, a width rule 1080p — either way the server's own answer decides)
        assert_eq!(resolution("1080", 1918, 802).as_deref(), Some("1080p"));
    }

    #[test]
    fn resolution_falls_back_to_frame_width() {
        assert_eq!(resolution("", 3840, 2160).as_deref(), Some("4K"));
        assert_eq!(resolution("", 1918, 802).as_deref(), Some("1080p")); // scope 1080p, by WIDTH
        assert_eq!(resolution("", 1280, 720).as_deref(), Some("720p"));
        assert_eq!(resolution("", 720, 480).as_deref(), Some("SD"));
        // the fallback speaks the class path's vocabulary: the same file must not badge "576p"
        // with a videoResolution and "SD" without one
        assert_eq!(
            resolution("", 1024, 576).as_deref(),
            resolution("576", 1024, 576).as_deref()
        );
        assert_eq!(resolution("", 0, 1080).as_deref(), Some("1080p")); // width absent → from height
        assert_eq!(resolution("", 0, 0), None); // no video at all (a show container) → no badge
    }

    /// The frame-loop hot path calls `episode_address` once per visible tile; identical inputs
    /// must reuse the cached allocation rather than rebuild it, and the LANGUAGE is part of the
    /// key so a per-thread locale change reads the right catalog instead of a stale one.
    #[test]
    fn episode_address_memo_reuses_identical_inputs_and_keys_on_language() {
        let en = episode_address(2, 3);
        assert_eq!(&*en, "S2 · E3");
        assert!(std::rc::Rc::ptr_eq(&en, &episode_address(2, 3)),
            "identical inputs must reuse the cached value, not rebuild it each call");

        let be = crate::i18n::language_on_this_thread_for_test(crate::i18n::Preference::Be);
        let be_addr = episode_address(2, 3);
        assert_eq!(&*be_addr, "С2 · Э3", "the same numbers must read in the other language");
        assert!(!std::rc::Rc::ptr_eq(&en, &be_addr), "language is part of the memo key");
        drop(be);

        let en_again = episode_address(2, 3);
        assert_eq!(&*en_again, "S2 · E3");
        assert!(std::rc::Rc::ptr_eq(&en, &en_again),
            "returning to English must restore the English cache entry");
    }
}

/// A calendar date from a `YYYY-MM-DD` - `"1 Feb 1921"`. ONE spelling, because the same value
/// is now drawn by two screens: detail's episode air dates and the person page's Born/Died line.
/// `year` is the fallback when the item carries only a year (an episode with no `originallyAvailableAt`);
/// pass 0 when there is none, and an unparseable date yields the empty string rather than a
/// half-formatted one — every caller draws a date line only when it is non-empty.
pub(crate) fn pretty_date(iso: &str, year: i64) -> String {
    let parts: Vec<&str> = iso.split('-').collect();
    if parts.len() == 3 {
        if let (Ok(y), Ok(mo), Ok(da)) = (
            parts[0].parse::<i64>(),
            parts[1].parse::<usize>(),
            parts[2].parse::<i64>(),
        ) {
            if let (Ok(y), Ok(m), Ok(d)) = (i32::try_from(y), u8::try_from(mo), u8::try_from(da)) {
                if let Some(date) = crate::i18n::current().date(y, m, d) { return date; }
            }
        }
    }
    if year > 0 {
        year.to_string()
    } else {
        String::new()
    }
}

/// The YEAR of an ISO date ("1976-11-12T00:00:00.0000000Z" or "1976-11-12"), or `None` when the
/// string does not start with one. Used where only the year matters (an age, a birth span).
pub(crate) fn year_of(iso: &str) -> Option<i64> {
    let head = iso.split(['-', 'T']).next()?.trim();
    let year = head.parse::<i64>().ok()?;
    (1000..=9999).contains(&year).then_some(year)
}

/// The calendar day of a Jellyfin timestamp, `YYYY-MM-DD`.
///
/// A premiere is a DAY, but the server sends it as an instant: its own midnight converted to UTC.
/// A server in Madrid therefore says `2008-05-29T22:00:00Z` for 30 May and one in New York
/// `2008-05-30T04:00:00Z`. The nearest UTC midnight is the day meant in both, whatever the
/// television's own zone is, so the afternoon belongs to the next day.
pub(crate) fn day_of(iso: &str) -> String {
    let (day, time) = iso.split_once('T').unwrap_or((iso, ""));
    let afternoon = time.get(..2).and_then(|h| h.parse::<u32>().ok()).is_some_and(|h| h >= 12);
    if afternoon { next_day(day) } else { None }.unwrap_or_else(|| day.to_string())
}

fn next_day(day: &str) -> Option<String> {
    let mut parts = day.split('-').map(|p| p.parse::<u32>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let last = match m {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let (y, m, d) = match (m, d) {
        (12, d) if d >= last => (y + 1, 1, 1),
        (m, d) if d >= last => (y, m + 1, 1),
        (m, d) => (y, m, d + 1),
    };
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// The current calendar year, from the system clock. Display arithmetic only: a biography's age is
/// not a domain date, so there is no injected clock to thread here.
pub(crate) fn current_year() -> Option<i64> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    // 31556952 is the mean Gregorian year; good enough to land on the right January.
    Some(1970 + secs / 31_556_952)
}

/// A review score, in the shape its own provider publishes it. The server normalises every provider
/// onto one 0-10 scale, which is not how any of them are quoted: Rotten Tomatoes and TMDB are
/// PERCENTAGES (9.1 → "91%") and IMDb is out of ten ("7.4"). Printing the raw 9.1 beside a tomato
/// would read as a 9.1% score, so the badge's number is put back into the provider's own units here.
pub(crate) fn rating_score(art: crate::metadata::RatingArt, value: f64) -> String {
    match art {
        crate::metadata::RatingArt::Imdb | crate::metadata::RatingArt::Community => {
            crate::i18n::current().decimal((value * 10.0).round() as i64, 1)
        }
        _ => percent((value * 10.0).round().clamp(0.0, 100.0) as i64),
    }
}

/// A whole percentage in the UI locale: the catalog pattern owns the sign's placement (Spanish and
/// Belarusian set it off with a no-break space; English does not).
pub(crate) fn percent(value: i64) -> String {
    crate::i18n::msg::core_percent(&crate::i18n::current().number(value))
}

/// `value` rounded to `scale` fractional digits, in the UI locale's numerals and separators.
pub(crate) fn decimal(value: f64, scale: i16) -> String {
    let factor = 10i64.pow(u32::try_from(scale).unwrap_or(0)) as f64;
    crate::i18n::current().decimal((value * factor).round() as i64, scale)
}

/// [`decimal`] that always carries a sign, as a delta is written (`+0.4`, `-1.2`).
pub(crate) fn signed_decimal(value: f64, scale: i16) -> String {
    let factor = 10i64.pow(u32::try_from(scale).unwrap_or(0)) as f64;
    let scaled = (value * factor).round() as i64;
    let digits = crate::i18n::current().decimal(scaled, scale);
    if scaled >= 0 {
        format!("+{digits}")
    } else {
        digits
    }
}

/// A bitrate given in kbps: `28.9 Mbps` from a megabit up, otherwise whole `640 kbps`, in the UI
/// locale's numerals and unit spelling.
pub(crate) fn bitrate(kbps: i64) -> String {
    if kbps >= 1000 {
        crate::i18n::msg::widgets_tracks_mbps(&decimal(kbps as f64 / 1000.0, 1))
    } else {
        crate::i18n::msg::widgets_tracks_kbps(&crate::i18n::current().number(kbps))
    }
}

/// A byte count in binary units with the UI locale's numerals — `2.50 GB`, `12.3 MB`, `640 kB`.
/// `scales` is the number of fractional digits for GB, MB and kB respectively; a count below a
/// kilobyte is whole bytes (`B`).
pub(crate) fn bytes(bytes: i64, scales: (i16, i16, i16)) -> String {
    use crate::i18n::msg;
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b >= K * K * K {
        msg::core_unit_gb(&decimal(b / (K * K * K), scales.0))
    } else if b >= K * K {
        msg::core_unit_mb(&decimal(b / (K * K), scales.1))
    } else if b >= K {
        msg::core_unit_kb(&decimal(b / K, scales.2))
    } else {
        msg::core_unit_b(&crate::i18n::current().number(bytes))
    }
}

/// The unit that trails a score, set a rung down in tertiary ink — see `widgets::RatingCell`.
///
/// Only IMDb has one. A percentage carries its `%` inside [`rating_score`] because there the sign
/// is part of the number, whereas "/10" is a note about the SCALE: it is what stops an 8.1 being
/// read against the 69% beside it, and it is the reason the two can share a row at all.
pub(crate) fn rating_suffix(art: crate::metadata::RatingArt) -> &'static str {
    match art {
        crate::metadata::RatingArt::Imdb | crate::metadata::RatingArt::Community => "/10",
        _ => "",
    }
}

#[cfg(test)]
#[test]
fn the_wall_clock_wraps_and_pads_where_a_duration_would_not() {
    assert_eq!(wall_clock(0), "00:00");
    assert_eq!(wall_clock(23 * 60 + 40), "23:40");
    assert_eq!(wall_clock(24 * 60), "00:00", "midnight is the next day's zero");
    assert_eq!(wall_clock(-1), "23:59", "and so is a minute before it");
    // A 2h10 film started at 23:05 ends tomorrow, and says so as a clock, not as 25:15.
    assert_eq!(ends_at(23 * 60 + 5, 130 * 60_000), "01:15");
    assert_eq!(ends_at(20 * 60, 9_610_336), "22:40");
    // A duration that is not a whole minute rounds DOWN: nobody plans around 40 seconds.
    assert_eq!(ends_at(0, 59_999), "00:00");
    assert_eq!(ends_at(0, -5), "00:00", "a negative length is not a time in the past");
}

#[cfg(test)]
mod year_tests {
    use super::*;

    #[test]
    fn a_premiere_is_the_day_the_server_meant_in_any_zone() {
        assert_eq!(day_of("2008-05-30T00:00:00.0000000Z"), "2008-05-30");
        assert_eq!(day_of("2008-05-29T22:00:00.0000000Z"), "2008-05-30", "Madrid, summer");
        assert_eq!(day_of("2008-05-30T04:00:00.0000000Z"), "2008-05-30", "New York");
        assert_eq!(day_of("2023-12-31T23:00:00Z"), "2024-01-01");
        assert_eq!(day_of("2024-02-28T23:00:00Z"), "2024-02-29");
        assert_eq!(day_of("2023-02-28T23:00:00Z"), "2023-03-01");
        assert_eq!(day_of("1976-11-12"), "1976-11-12");
        assert_eq!(day_of(""), "");
        assert_eq!(day_of("unknownT23"), "unknown");
    }

    #[test]
    fn year_of_reads_the_leading_year_of_both_server_shapes() {
        assert_eq!(year_of("1976-11-12T00:00:00.0000000Z"), Some(1976));
        assert_eq!(year_of("1976-11-12"), Some(1976));
        assert_eq!(year_of(""), None);
        assert_eq!(year_of("unknown"), None);
        assert_eq!(year_of("0001-01-01"), None, "a sentinel year is not a birth date");
    }

    #[test]
    fn current_year_is_this_century() {
        let y = current_year().expect("a clock");
        assert!(y >= 2020 && y <= 2100, "got {y}");
    }
}
